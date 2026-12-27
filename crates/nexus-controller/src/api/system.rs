use axum::{
    extract::{Query, State},
    Json,
};
use nexus_browser::{capabilities, detect};
use nexus_core::{
    audit,
    config::create_private_dir,
    rbac::Permission,
    store::{self, settings::AppSettings},
    Error,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{ApiResult, AppState, Body, Session};

pub async fn overview(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    let restricted = session.user.is_restricted();
    let nodes = if restricted { Vec::new() } else { store::nodes::list(&app.db)? };
    let profiles = session.profiles(&app)?;
    let running = app.profiles.running();
    let proxies = session.proxies(&app)?;
    let can_audit = session.user.allows(Permission::ViewAudit);
    let activity = if can_audit { Some(audit::list(&app.db, "", None, 8)?) } else { None };
    Ok(Json(json!({
        "environments": session.environments(&app)?.len(),
        "profiles": profiles.len(),
        "profiles_running": running.iter().filter(|(id, _)| profiles.iter().any(|p| p.id == *id)).count(),
        "proxies": proxies.len(),
        "proxies_running": proxies.iter().filter(|proxy| app.proxies.is_running(&proxy.id)).count(),
        "nodes": nodes.len(),
        "nodes_online": nodes.iter().filter(|node| node.online).count(),
        "runs_active": if restricted { 0 } else { app.automation.active_count() },
        "history": app.monitor.history(),
        "api": app.monitor.api(),
        "activity": activity,
    })))
}

#[derive(Deserialize)]
pub struct LogQuery {
    #[serde(default = "info")]
    severity: String,
    #[serde(default)]
    search: String,
}

fn info() -> String {
    "info".into()
}

pub async fn logs(State(app): AppState, session: Session, Query(query): Query<LogQuery>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ViewAudit)?;
    Ok(Json(json!(app.logs.query(&query.severity, &query.search, 500))))
}

#[derive(Deserialize)]
pub struct AuditQuery {
    #[serde(default)]
    search: String,
    before: Option<i64>,
}

pub async fn audit(State(app): AppState, session: Session, Query(query): Query<AuditQuery>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ViewAudit)?;
    Ok(Json(json!(audit::list(&app.db, &query.search, query.before, 100)?)))
}

pub async fn verify_audit(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ViewAudit)?;
    Ok(Json(json!(audit::verify(&app.db)?)))
}

pub async fn notifications(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    // Alerts name things of every environment.
    if session.user.is_restricted() {
        return Ok(Json(json!([])));
    }
    Ok(Json(json!(store::notifications::list(&app.db, 50)?)))
}

pub async fn read_notifications(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProfiles)?;
    if !session.user.is_restricted() {
        store::notifications::mark_all_read(&app.db)?;
    }
    Ok(Json(json!({})))
}

pub async fn settings(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    let settings = app.settings()?;
    let path = settings.browser_path.clone();
    let browsers = tokio::task::spawn_blocking(move || detect::installed(&path))
        .await
        .map_err(|_| Error::internal("browser detection failed"))?;
    Ok(Json(json!({
        "settings": settings,
        "capabilities": nexus_agent::capabilities::collect(&browsers),
        "identity": capabilities::identity(),
        "browsers": browsers,
        "data_dir": app.config.data_dir,
        "address": format!("{}:{}", app.config.server.host, app.config.server.port),
        "tls": app.config.tls().is_some(),
    })))
}

pub async fn save_settings(
    State(app): AppState,
    session: Session,
    Body(input): Body<AppSettings>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageSettings)?;
    app.audited(session.name(), "settings.update", "", store::settings::save(&app.db, &input))?;
    Ok(Json(json!(input)))
}

pub async fn backup_database(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageSettings)?;
    let dir = app.dir("backups");
    create_private_dir(&dir)?;
    let path = dir.join(format!("nexus-{}.db", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
    app.audited(session.name(), "database.backup", "", app.db.backup_to(&path))?;
    Ok(Json(json!({ "path": path })))
}
