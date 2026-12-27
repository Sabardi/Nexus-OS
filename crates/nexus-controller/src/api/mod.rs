//! HTTP API. Every handler that needs a signed-in user takes [`Session`] and
//! names the permission it requires.

mod accounts;
mod assets;
mod automation;
mod environments;
mod lab;
mod network;
mod nodes;
mod profiles;
mod proxies;
mod system;

use std::{collections::HashSet, sync::Arc, time::Instant};

use axum::{
    extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Request, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use nexus_core::{
    auth::User,
    rbac::Permission,
    store::{self, environments::Environment, profiles::Profile, proxies::Proxy},
    Error, ErrorKind,
};
use serde_json::json;

use crate::App;

pub type AppState = State<Arc<App>>;
pub type ApiResult<T> = Result<T, ApiError>;

const COOKIE: &str = "nexus_session";
const MAX_BODY: usize = 2 * 1024 * 1024;

pub struct ApiError(pub Error);

impl<E: Into<Error>> From<E> for ApiError {
    fn from(error: E) -> Self {
        Self(error.into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self.0.kind {
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
            ErrorKind::Conflict => StatusCode::CONFLICT,
            ErrorKind::Unauthorized | ErrorKind::MfaRequired => StatusCode::UNAUTHORIZED,
            ErrorKind::Forbidden => StatusCode::FORBIDDEN,
            ErrorKind::ApprovalRequired => StatusCode::PRECONDITION_REQUIRED,
            ErrorKind::Unsupported => StatusCode::NOT_IMPLEMENTED,
            ErrorKind::Internal => {
                tracing::error!("{}", self.0);
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        let body = json!({ "error": { "code": self.0.kind.code(), "message": self.0.message } });
        (status, Json(body)).into_response()
    }
}

/// JSON body whose errors use the same format as all others.
pub struct Body<T>(pub T);

impl<T: serde::de::DeserializeOwned, S: Send + Sync> FromRequest<S> for Body<T> {
    type Rejection = ApiError;
    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        let Json(value) =
            Json::<T>::from_request(request, state).await.map_err(|rejection| Error::invalid(rejection.body_text()))?;
        Ok(Self(value))
    }
}

pub struct Session {
    pub user: User,
}

impl Session {
    pub fn require(&self, app: &App, permission: Permission) -> ApiResult<()> {
        if self.user.allows(permission) {
            return Ok(());
        }
        app.audit_denied(&self.user, &format!("{permission:?}"))?;
        Err(Error::new(ErrorKind::Forbidden, "your role does not allow this").into())
    }

    /// Things that were not shared with a person do not exist for them.
    pub fn profile(&self, app: &App, id: &str) -> ApiResult<Profile> {
        let profile = store::profiles::get(&app.db, id)?;
        if !self.user.sees_environment(&profile.environment_id) {
            return Err(Error::not_found("profile").into());
        }
        Ok(profile)
    }

    pub fn profiles(&self, app: &App) -> ApiResult<Vec<Profile>> {
        let mut profiles = store::profiles::list(&app.db, None)?;
        profiles.retain(|profile| self.user.sees_environment(&profile.environment_id));
        Ok(profiles)
    }

    pub fn environment(&self, app: &App, id: &str) -> ApiResult<Environment> {
        if !self.user.sees_environment(id) {
            return Err(Error::not_found("environment").into());
        }
        Ok(store::environments::get(&app.db, id)?)
    }

    pub fn environments(&self, app: &App) -> ApiResult<Vec<Environment>> {
        let mut environments = store::environments::list(&app.db)?;
        environments.retain(|environment| self.user.sees_environment(&environment.id));
        Ok(environments)
    }

    /// Proxies, limited to those that the person's environments use.
    pub fn proxies(&self, app: &App) -> ApiResult<Vec<Proxy>> {
        let mut proxies = store::proxies::list(&app.db)?;
        if self.user.is_restricted() {
            let environments = self.environments(app)?;
            let profiles = self.profiles(app)?;
            let used: HashSet<&String> = environments
                .iter()
                .flat_map(|e| [&e.proxy_id, &e.failover_proxy_id])
                .chain(profiles.iter().map(|p| &p.proxy_id))
                .flatten()
                .collect();
            proxies.retain(|proxy| used.contains(&proxy.id));
        }
        Ok(proxies)
    }

    pub fn proxy(&self, app: &App, id: &str) -> ApiResult<Proxy> {
        let mut proxies = self.proxies(app)?.into_iter();
        Ok(proxies.find(|proxy| proxy.id == id).ok_or_else(|| Error::not_found("proxy"))?)
    }

    pub fn name(&self) -> &str {
        &self.user.username
    }
}

impl FromRequestParts<Arc<App>> for Session {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, ApiError> {
        let token =
            session_token(&parts.headers).ok_or_else(|| Error::new(ErrorKind::Unauthorized, "please sign in"))?;
        Ok(Self { user: app.accounts.authenticate(token)? })
    }
}

pub fn session_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

pub fn router(app: Arc<App>) -> Router {
    let api = Router::new()
        .route("/status", get(accounts::status))
        .route("/setup", post(accounts::setup))
        .route("/login", post(accounts::login))
        .route("/logout", post(accounts::logout))
        .route("/me/password", post(accounts::change_password))
        .route("/me/mfa/start", post(accounts::start_mfa))
        .route("/me/mfa/enable", post(accounts::enable_mfa))
        .route("/me/mfa/disable", post(accounts::disable_mfa))
        .route("/users", get(accounts::list).post(accounts::create))
        .route("/users/{id}", put(accounts::update).delete(accounts::delete))
        .route("/users/{id}/password", post(accounts::reset_password))
        .route("/users/{id}/environments", put(accounts::share))
        .route("/users/{id}/mfa", axum::routing::delete(accounts::reset_mfa))
        .route("/overview", get(system::overview))
        .route("/environments", get(environments::list).post(environments::create))
        .route("/environments/import", post(environments::import))
        .route("/environments/{id}", put(environments::update).delete(environments::delete))
        .route("/environments/{id}/start", post(environments::start))
        .route("/environments/{id}/stop", post(environments::stop))
        .route("/environments/{id}/clone", post(environments::clone))
        .route("/environments/{id}/export", get(environments::export))
        .route("/profiles", get(profiles::list).post(profiles::create))
        .route("/profiles/bulk", post(profiles::create_many))
        .route("/profiles/{id}", put(profiles::update).delete(profiles::delete))
        .route("/profiles/{id}/start", post(profiles::start))
        .route("/profiles/{id}/device-test", post(profiles::start_device))
        .route("/profiles/{id}/stop", post(profiles::stop))
        .route("/profiles/{id}/clone", post(profiles::clone))
        .route("/profiles/{id}/backups", get(profiles::backups).post(profiles::backup))
        .route("/profiles/{id}/restore", post(profiles::restore))
        .route("/proxies", get(proxies::list).post(proxies::create))
        .route("/proxies/share", get(proxies::public_address).post(proxies::share))
        .route("/proxies/connect", post(proxies::connect))
        .route("/proxies/{id}/code", post(proxies::code))
        .route("/proxies/{id}", put(proxies::update).delete(proxies::delete))
        .route("/proxies/{id}/start", post(proxies::start))
        .route("/proxies/{id}/stop", post(proxies::stop))
        .route("/proxies/{id}/verify", post(proxies::verify))
        .route("/ips", get(proxies::list_ips).post(proxies::create_ip))
        .route("/ips/{id}", put(proxies::update_ip).delete(proxies::delete_ip))
        .route("/ips/{id}/verify", post(proxies::verify_ip))
        .route("/nodes", get(nodes::list))
        .route("/nodes/token", post(nodes::token))
        .route("/membership", get(nodes::membership).post(nodes::join).delete(nodes::leave))
        .route("/membership/remote-control", post(nodes::remote_control))
        .route("/nodes/{id}", axum::routing::delete(nodes::delete))
        .route("/nodes/{id}/commands", get(nodes::commands).post(nodes::command))
        .route("/automation/tasks", get(automation::list).post(automation::create))
        .route("/automation/tasks/{id}", put(automation::update).delete(automation::delete))
        .route("/automation/tasks/{id}/run", post(automation::run))
        .route("/automation/runs", get(automation::runs))
        .route("/automation/runs/{id}/pause", post(automation::pause))
        .route("/automation/runs/{id}/cancel", post(automation::cancel))
        .route("/automation/runs/{id}/files/{file}", get(automation::file))
        .route("/fingerprint/inspect", post(lab::inspect))
        .route("/fingerprint/history", get(lab::history))
        .route("/fingerprint/history/{id}", get(lab::get).delete(lab::delete))
        .route("/fingerprint/compare", get(lab::compare))
        .route("/devices", get(lab::devices).post(lab::create_device))
        .route("/devices/check", post(lab::check_device))
        .route("/devices/{id}", put(lab::update_device).delete(lab::delete_device))
        .route("/network/ip", post(lab::ip))
        .route("/network/ip/metadata", post(lab::metadata))
        .route("/network/diagnostics", post(lab::diagnostics))
        .route("/network/history", get(lab::network_history).delete(lab::clear_network_history))
        .route("/network/report", get(network::report))
        .route("/network/operations", get(network::operations))
        .route("/network/baseline", get(network::check).post(network::save))
        .route("/logs", get(system::logs))
        .route("/audit", get(system::audit))
        .route("/audit/verify", get(system::verify_audit))
        .route("/notifications", get(system::notifications))
        .route("/notifications/read", post(system::read_notifications))
        .route("/settings", get(system::settings).put(system::save_settings))
        .route("/system/backup", post(system::backup_database))
        .fallback(|| async { ApiError(Error::not_found("address")) })
        .layer(middleware::from_fn(require_app_header))
        .layer(middleware::from_fn_with_state(app.clone(), measure));
    Router::new()
        .nest("/api/v1", api.clone())
        // The dashboard, which always has the same version as the program.
        .nest("/api", api)
        .fallback(assets::serve)
        .layer(middleware::from_fn_with_state(app.clone(), check_host))
        // Agents authenticate with signatures and may use any host name.
        .route(nexus_agent::protocol::ENROLL_PATH, post(nodes::enroll))
        .route(nexus_agent::protocol::HEARTBEAT_PATH, post(nodes::heartbeat))
        .route("/agent/v1/ip", get(nodes::caller_ip))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .layer(middleware::from_fn(security_headers))
        .with_state(app)
}

/// A page on another site cannot add this header without a CORS permission,
/// which NEXUS never grants. Together with SameSite=Strict this stops CSRF.
async fn require_app_header(request: Request, next: Next) -> Response {
    let safe = matches!(*request.method(), Method::GET | Method::HEAD);
    if !safe && request.headers().get("x-nexus-request").is_none() {
        return ApiError(Error::new(ErrorKind::Forbidden, "missing X-Nexus-Request header")).into_response();
    }
    next.run(request).await
}

/// Refuse unknown host names, which stops DNS rebinding attacks.
async fn check_host(State(app): AppState, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .or_else(|| request.uri().authority().map(|authority| authority.as_str()))
        .unwrap_or_default();
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
    };
    let server = &app.config.server;
    let allowed = ["localhost", "127.0.0.1", "[::1]"].contains(&name)
        || name.trim_matches(['[', ']']) == server.host.to_string()
        || server.allowed_hosts.iter().any(|allowed| allowed.eq_ignore_ascii_case(name));
    if !allowed {
        let message = "this host name is not in server.allowed_hosts";
        return ApiError(Error::new(ErrorKind::Forbidden, message)).into_response();
    }
    next.run(request).await
}

async fn measure(State(app): AppState, request: Request, next: Next) -> Response {
    let started = Instant::now();
    let response = next.run(request).await;
    app.monitor.record_request(started.elapsed(), response.status().is_server_error());
    response
}

async fn security_headers(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        ("content-security-policy", "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        ("cross-origin-opener-policy", "same-origin"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    headers.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    response
}
