use axum::{
    extract::{Path, State},
    Json,
};
use nexus_core::{
    rbac::Permission,
    secrets::Sensitive,
    store::{self, ip_inventory::IpInput, proxies::ProxyInput},
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{ApiResult, AppState, Body, Session};

pub async fn list(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    let views: Vec<_> = session.proxies(&app)?.into_iter().map(|p| app.proxy_view(p)).collect();
    Ok(Json(json!(views)))
}

#[derive(Deserialize)]
pub struct Save {
    proxy: ProxyInput,
    /// Leave out to keep the stored password.
    #[serde(default)]
    password: Option<Sensitive>,
}

pub async fn create(State(app): AppState, session: Session, Body(input): Body<Save>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    let name = input.proxy.name.clone();
    let created = app.save_proxy(None, input.proxy, input.password).await;
    let proxy = app.audited(session.name(), "proxy.create", &name, created)?;
    Ok(Json(json!(app.proxy_view(proxy))))
}

pub async fn update(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Save>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    let name = input.proxy.name.clone();
    let updated = app.save_proxy(Some(&id), input.proxy, input.password).await;
    let proxy = app.audited(session.name(), "proxy.update", &name, updated)?;
    Ok(Json(json!(app.proxy_view(proxy))))
}

pub async fn delete(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    let name = store::proxies::get(&app.db, &id)?.name;
    app.audited(session.name(), "proxy.delete", &name, app.delete_proxy(&id))?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Approval {
    #[serde(default)]
    approve: bool,
}

pub async fn start(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Approval>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProxies)?;
    let name = session.proxy(&app, &id)?.name;
    let started = app.start_proxy(&id, input.approve).await;
    app.audited(session.name(), "proxy.start", &name, started)?;
    Ok(Json(json!(app.proxy_view(store::proxies::get(&app.db, &id)?))))
}

pub async fn stop(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Approval>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProxies)?;
    let name = session.proxy(&app, &id)?.name;
    let stopped = app.stop_proxy(&id, input.approve).await;
    app.audited(session.name(), "proxy.stop", &name, stopped)?;
    Ok(Json(json!(app.proxy_view(store::proxies::get(&app.db, &id)?))))
}

pub async fn verify(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProxies)?;
    session.proxy(&app, &id)?;
    Ok(Json(json!(app.verify_proxy(&id).await?)))
}

pub async fn list_ips(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    if session.user.is_restricted() {
        return Ok(Json(json!([])));
    }
    Ok(Json(json!(store::ip_inventory::list(&app.db)?)))
}

pub async fn create_ip(
    State(app): AppState,
    session: Session,
    Body(mut input): Body<IpInput>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    input.validate()?;
    let created = store::ip_inventory::save(&app.db, None, &input);
    Ok(Json(json!(app.audited(session.name(), "ip.create", &input.address, created)?)))
}

pub async fn update_ip(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(mut input): Body<IpInput>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    input.validate()?;
    let updated = store::ip_inventory::save(&app.db, Some(&id), &input);
    Ok(Json(json!(app.audited(session.name(), "ip.update", &input.address, updated)?)))
}

pub async fn delete_ip(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    let address = store::ip_inventory::get(&app.db, &id)?.address;
    app.audited(session.name(), "ip.delete", &address, store::ip_inventory::delete(&app.db, &id))?;
    Ok(Json(json!({})))
}

pub async fn verify_ip(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProxies)?;
    Ok(Json(json!(app.verify_ip(&id).await?)))
}

/// The address that websites see now, as a suggestion for a server code.
pub async fn public_address(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    let address = nexus_net::egress::direct_ip(&app.settings()?.egress_echo_url, None).await.ok();
    Ok(Json(json!({ "address": address })))
}

#[derive(Deserialize)]
pub struct Share {
    name: String,
    port: u16,
    #[serde(default)]
    approve: bool,
}

pub async fn share(State(app): AppState, session: Session, Body(input): Body<Share>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    let shared = app.share_connection(&input.name, input.port, input.approve).await;
    let proxy = app.audited(session.name(), "proxy.share", &input.name, shared)?;
    Ok(Json(json!(app.proxy_view(proxy))))
}

#[derive(Deserialize)]
pub struct CodeRequest {
    host: String,
}

pub async fn code(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<CodeRequest>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    let name = store::proxies::get(&app.db, &id)?.name;
    let code = app.audited(session.name(), "proxy.show_code", &name, app.share_code(&id, &input.host))?;
    Ok(Json(json!({ "code": code.expose() })))
}

#[derive(Deserialize)]
pub struct Connect {
    name: String,
    code: Sensitive,
    #[serde(default)]
    ownership_confirmed: bool,
}

pub async fn connect(State(app): AppState, session: Session, Body(input): Body<Connect>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageProxies)?;
    let connected = app.connect_server(&input.name, input.code.expose(), input.ownership_confirmed).await;
    let (proxy, report) = app.audited(session.name(), "proxy.connect", &input.name, connected)?;
    Ok(Json(json!({ "proxy": app.proxy_view(proxy), "report": report })))
}
