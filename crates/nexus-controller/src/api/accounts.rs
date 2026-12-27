use axum::{
    extract::{Path, State},
    http::{header, HeaderMap},
    response::IntoResponse,
    Json,
};
use nexus_core::{
    audit::{self, Outcome},
    rbac::{Permission, Role},
    secrets::Sensitive,
    Error, ErrorKind,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{session_token, ApiResult, AppState, Body, Session, COOKIE};
use crate::App;

#[derive(Deserialize)]
pub struct Credentials {
    username: String,
    password: Sensitive,
    /// Second step, if the account uses one.
    code: Option<String>,
}

#[derive(Deserialize)]
pub struct Setup {
    token: String,
    username: String,
    password: Sensitive,
}

fn cookie(app: &App, token: &str, max_age: i64) -> [(header::HeaderName, String); 1] {
    let secure = if app.config.tls().is_some() { "; Secure" } else { "" };
    let value = format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}");
    [(header::SET_COOKIE, value)]
}

/// Public: tells the dashboard whether to show setup, sign-in or the app.
pub async fn status(State(app): AppState, headers: HeaderMap) -> ApiResult<Json<Value>> {
    let user = session_token(&headers).and_then(|token| app.accounts.authenticate(token).ok());
    Ok(Json(json!({
        "app": "nexus-os",
        "version": env!("CARGO_PKG_VERSION"),
        "setup_required": app.setup_token().is_some(),
        "permissions": user.as_ref().map(|user| user.permissions()),
        "user": user,
    })))
}

pub async fn setup(State(app): AppState, Body(input): Body<Setup>) -> ApiResult<impl IntoResponse> {
    let expected = app.setup_token().ok_or_else(|| Error::conflict("setup is already complete"))?;
    if nexus_core::auth::token_hash(&expected) != nexus_core::auth::token_hash(input.token.trim()) {
        return Err(
            Error::new(ErrorKind::Unauthorized, "the setup code is wrong; copy it from the NEXUS window").into()
        );
    }
    let created = app.accounts.create_first_owner(&input.username, &input.password);
    let user = app.audited(&input.username, "account.setup", &input.username, created)?;
    app.finish_setup();
    let token = app.accounts.open_session(&user.id)?;
    Ok((cookie(&app, &token, app.config.security.session_hours * 3600), Json(json!({}))))
}

pub async fn login(State(app): AppState, Body(input): Body<Credentials>) -> ApiResult<impl IntoResponse> {
    // Password hashing is deliberately slow, so it must not block other requests.
    let worker = app.clone();
    let username = input.username.clone();
    let result =
        tokio::task::spawn_blocking(move || worker.sign_in(&input.username, &input.password, input.code.as_deref()))
            .await
            .map_err(|_| Error::internal("sign-in failed"))?;
    if let Err(error) = &result {
        if error.kind == ErrorKind::MfaRequired {
            // Not finished yet, so neither a success nor a failure.
            return Err(error.clone().into());
        }
    }
    // Names that are not accounts are not recorded: people type passwords into the wrong field.
    let known = app.accounts.list()?.iter().any(|user| user.username.eq_ignore_ascii_case(&username));
    let actor = if known { username.as_str() } else { "unknown" };
    let token = app.audited(actor, "account.login", actor, result)?;
    Ok((cookie(&app, &token, app.config.security.session_hours * 3600), Json(json!({}))))
}

pub async fn logout(State(app): AppState, session: Session, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    if let Some(token) = session_token(&headers) {
        app.accounts.logout(token)?;
    }
    audit::record(&app.db, session.name(), "account.logout", session.name(), Outcome::Success, "")?;
    Ok((cookie(&app, "", 0), Json(json!({}))))
}

#[derive(Deserialize)]
pub struct PasswordChange {
    current: Sensitive,
    new: Sensitive,
}

pub async fn change_password(
    State(app): AppState,
    session: Session,
    Body(input): Body<PasswordChange>,
) -> ApiResult<impl IntoResponse> {
    if !app.accounts.check_password(&session.user.id, &input.current)? {
        return Err(Error::invalid("the current password is wrong").into());
    }
    let changed = app.accounts.set_password(&session.user.id, &input.new);
    app.audited(session.name(), "account.password", session.name(), changed)?;
    let token = app.accounts.open_session(&session.user.id)?;
    Ok((cookie(&app, &token, app.config.security.session_hours * 3600), Json(json!({}))))
}

pub async fn list(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageUsers)?;
    Ok(Json(json!(app.accounts.list()?)))
}

#[derive(Deserialize)]
pub struct NewUser {
    username: String,
    password: Sensitive,
    role: Role,
}

pub async fn create(State(app): AppState, session: Session, Body(input): Body<NewUser>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageUsers)?;
    let created = app.accounts.create(&input.username, &input.password, input.role);
    Ok(Json(json!(app.audited(session.name(), "user.create", &input.username, created)?)))
}

#[derive(Deserialize)]
pub struct UserUpdate {
    role: Role,
    disabled: bool,
}

pub async fn update(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<UserUpdate>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageUsers)?;
    let name = app.accounts.get(&id)?.username;
    let updated = app.accounts.update(&id, input.role, input.disabled);
    Ok(Json(json!(app.audited(session.name(), "user.update", &name, updated)?)))
}

pub async fn delete(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageUsers)?;
    let name = app.accounts.get(&id)?.username;
    app.audited(session.name(), "user.delete", &name, app.accounts.delete(&id))?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct PasswordReset {
    password: Sensitive,
}

pub async fn reset_password(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<PasswordReset>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageUsers)?;
    let name = app.accounts.get(&id)?.username;
    app.audited(session.name(), "user.reset_password", &name, app.accounts.set_password(&id, &input.password))?;
    Ok(Json(json!({})))
}

/// The QR code as rows of `1` (dark) and `0`, which the dashboard draws.
fn qr_rows(text: &str) -> Result<Vec<String>, Error> {
    let code = qrcode::QrCode::new(text).map_err(|_| Error::internal("the QR code cannot be drawn"))?;
    let dark = |color: &qrcode::Color| if *color == qrcode::Color::Dark { '1' } else { '0' };
    Ok(code.to_colors().chunks(code.width()).map(|row| row.iter().map(dark).collect()).collect())
}

pub async fn start_mfa(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    let secret = app.start_mfa(&session.user)?;
    let qr = qr_rows(&nexus_core::mfa::enrollment_url(session.name(), &secret))?;
    Ok(Json(json!({ "secret": secret, "qr": qr })))
}

#[derive(Deserialize)]
pub struct Code {
    code: String,
}

pub async fn enable_mfa(State(app): AppState, session: Session, Body(input): Body<Code>) -> ApiResult<Json<Value>> {
    let enabled = app.enable_mfa(&session.user, &input.code);
    let codes = app.audited(session.name(), "account.mfa_on", session.name(), enabled)?;
    Ok(Json(json!({ "recovery_codes": codes })))
}

#[derive(Deserialize)]
pub struct Confirmation {
    password: Sensitive,
}

pub async fn disable_mfa(
    State(app): AppState,
    session: Session,
    Body(input): Body<Confirmation>,
) -> ApiResult<Json<Value>> {
    if !app.accounts.check_password(&session.user.id, &input.password)? {
        return Err(Error::invalid("the current password is wrong").into());
    }
    let disabled = app.accounts.disable_mfa(&session.user.id);
    app.audited(session.name(), "account.mfa_off", session.name(), disabled)?;
    Ok(Json(json!({})))
}

/// For a person who lost both the phone and the recovery codes.
pub async fn reset_mfa(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageUsers)?;
    let name = app.accounts.get(&id)?.username;
    app.audited(session.name(), "user.reset_mfa", &name, app.accounts.disable_mfa(&id))?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Share {
    /// `null` gives access to all environments, also future ones.
    environments: Option<Vec<String>>,
}

pub async fn share(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Share>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageUsers)?;
    let name = app.accounts.get(&id)?.username;
    let shared = app.accounts.share(&id, input.environments.as_deref());
    Ok(Json(json!(app.audited(session.name(), "user.share", &name, shared)?)))
}
