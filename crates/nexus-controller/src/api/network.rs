use axum::{extract::State, Json};
use nexus_core::rbac::Permission;
use nexus_net::operations::{self, REGISTRY};
use serde_json::{json, Value};

use super::{ApiResult, AppState, Session};
use crate::services::network::inspect;

pub async fn report(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::InspectNetwork)?;
    operations::authorize("network.inspect", true)?;
    let report = inspect().await?;
    let mut value = json!(report);
    value["protected_ports"] = json!(app.protected_ports(&report));
    Ok(Json(value))
}

pub async fn operations(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    Ok(Json(json!(REGISTRY)))
}

/// Compare the current management settings with the saved reference.
pub async fn check(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::InspectNetwork)?;
    let Some(baseline) = app.saved_baseline()? else { return Ok(Json(json!({ "saved": null }))) };
    let current = inspect().await?.baseline();
    let comparison = baseline.compare(&current);
    Ok(Json(json!({
        "saved": baseline.taken_at,
        "checked": current.taken_at,
        "changes": comparison.changes,
        "unchecked": comparison.unchecked,
    })))
}

pub async fn save(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageSettings)?;
    let saved = app.save_baseline().await;
    let baseline = app.audited(session.name(), "network.save_baseline", "", saved)?;
    Ok(Json(json!({
        "saved": baseline.taken_at,
        "checked": baseline.taken_at,
        "changes": [],
        "unchecked": baseline.unreadable,
    })))
}
