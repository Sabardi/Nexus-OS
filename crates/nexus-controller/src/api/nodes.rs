use std::net::SocketAddr;

use axum::{
    body::Bytes,
    extract::{ConnectInfo, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use nexus_agent::protocol::{EnrollRequest, EnrollResponse, RequestProof, HEADERS};
use nexus_core::{rbac::Permission, secrets::Sensitive, store, Error, ErrorKind};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{ApiResult, AppState, Body, Session};

const TOKEN_MINUTES: i64 = 15;

pub async fn list(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    if session.user.is_restricted() {
        return Ok(Json(json!([])));
    }
    Ok(Json(json!(store::nodes::list(&app.db)?)))
}

pub async fn token(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageNodes)?;
    let token = store::nodes::create_token(&app.db, session.name(), TOKEN_MINUTES);
    let token = app.audited(session.name(), "node.create_token", "", token)?;
    Ok(Json(json!({
        "token": token,
        "code": app.invitation(&token)?.expose(),
        "minutes": TOKEN_MINUTES,
        // Other computers can only connect when the controller listens beyond loopback.
        "remote_ready": !app.config.server.host.is_loopback(),
        "port": app.config.server.port,
    })))
}

pub async fn delete(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageNodes)?;
    let name = store::nodes::get(&app.db, &id)?.name;
    app.audited(session.name(), "node.delete", &name, store::nodes::delete(&app.db, &id))?;
    Ok(Json(json!({})))
}

pub async fn commands(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    // Results include the network configuration of the node.
    session.require(&app, Permission::InspectNetwork)?;
    Ok(Json(json!(store::nodes::commands(&app.db, &id, 20)?)))
}

#[derive(Deserialize)]
pub struct Command {
    action: String,
    target: Option<String>,
}

pub async fn command(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Command>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageNodes)?;
    Ok(Json(json!(app.queue_node_command(session.name(), &id, &input.action, input.target.as_deref())?)))
}

/// Whether this computer is itself a node of another NEXUS.
pub async fn membership(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageNodes)?;
    Ok(Json(json!(app.membership())))
}

#[derive(Deserialize)]
pub struct Join {
    code: Sensitive,
    name: String,
    #[serde(default)]
    remote_control: bool,
}

pub async fn join(State(app): AppState, session: Session, Body(input): Body<Join>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageNodes)?;
    let joined = app.join(input.code.expose(), &input.name, input.remote_control).await;
    app.audited(session.name(), "node.join", &input.name, joined)?;
    Ok(Json(json!(app.membership())))
}

#[derive(Deserialize)]
pub struct RemoteControl {
    allowed: bool,
}

pub async fn remote_control(
    State(app): AppState,
    session: Session,
    Body(input): Body<RemoteControl>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageNodes)?;
    let action = if input.allowed { "node.allow_control" } else { "node.forbid_control" };
    app.audited(session.name(), action, "", app.allow_remote_control(input.allowed))?;
    Ok(Json(json!(app.membership())))
}

pub async fn leave(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageNodes)?;
    app.audited(session.name(), "node.leave", "", app.leave())?;
    Ok(Json(json!(app.membership())))
}

pub async fn enroll(State(app): AppState, Body(request): Body<EnrollRequest>) -> ApiResult<Json<EnrollResponse>> {
    Ok(Json(app.enroll_node(&request)?))
}

pub async fn heartbeat(State(app): AppState, headers: HeaderMap, body: Bytes) -> ApiResult<Response> {
    let [node_id, timestamp, nonce, signature] =
        HEADERS.map(|name| headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_owned());
    let proof = RequestProof {
        node_id,
        timestamp: timestamp.parse().map_err(|_| Error::new(ErrorKind::Unauthorized, "missing agent signature"))?,
        nonce,
        signature,
    };
    Ok(match app.heartbeat(&proof, &body)? {
        Some(reply) => Json(reply).into_response(),
        None => StatusCode::GONE.into_response(),
    })
}

/// The caller's address as text, so a controller can serve as its own egress
/// check service instead of a third party.
pub async fn caller_ip(ConnectInfo(peer): ConnectInfo<SocketAddr>) -> String {
    peer.ip().to_canonical().to_string()
}
