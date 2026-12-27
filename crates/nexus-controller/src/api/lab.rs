//! Fingerprint lab, device settings and network inspection.

use std::net::IpAddr;

use axum::{
    extract::{Path, Query, State},
    Json,
};
use nexus_core::{
    rbac::Permission,
    store::{self, inspections::BrowserInspection},
    Error,
};
use nexus_lab::{
    device::{self, Device},
    inspection,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{ApiResult, AppState, Body, Session};
use crate::{services::lab::InspectionReport, App};

const HISTORY: usize = 200;

#[derive(Deserialize)]
pub struct Inspect {
    profile_id: String,
    /// Apply the device settings of the profile, too.
    #[serde(default)]
    device: bool,
    /// Without a window. Some values differ from a normal browser.
    #[serde(default)]
    headless: bool,
}

pub async fn inspect(State(app): AppState, session: Session, Body(input): Body<Inspect>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProfiles)?;
    let profile = session.profile(&app, &input.profile_id)?;
    // In its own task, so that the browser is closed even if the caller goes away.
    let worker = app.clone();
    let inspected =
        tokio::spawn(async move { worker.inspect_profile(&input.profile_id, input.device, input.headless).await })
            .await
            .map_err(|_| Error::internal("the inspection failed"))?;
    Ok(Json(json!(app.audited(session.name(), "fingerprint.inspect", &profile.name, inspected)?)))
}

/// Inspections of deleted profiles are visible only to people who see everything.
fn visible(app: &App, session: &Session, inspection: &BrowserInspection) -> bool {
    match &inspection.profile_id {
        Some(id) => session.profile(app, id).is_ok(),
        None => !session.user.is_restricted(),
    }
}

fn find(app: &App, session: &Session, id: &str) -> ApiResult<BrowserInspection> {
    let inspection = store::inspections::get_browser(&app.db, id)?;
    if !visible(app, session, &inspection) {
        return Err(Error::not_found("inspection").into());
    }
    Ok(inspection)
}

pub async fn history(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    let mut all = store::inspections::list_browser(&app.db, HISTORY)?;
    all.retain(|inspection| visible(&app, &session, inspection));
    Ok(Json(json!(all)))
}

pub async fn get(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    Ok(Json(json!(find(&app, &session, &id)?)))
}

pub async fn delete(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let title = find(&app, &session, &id)?.title;
    let deleted = store::inspections::delete_browser(&app.db, &id);
    app.audited(session.name(), "fingerprint.delete", &title, deleted)?;
    Ok(Json(json!({})))
}

#[derive(Deserialize)]
pub struct Pair {
    first: String,
    second: String,
}

pub async fn compare(State(app): AppState, session: Session, Query(pair): Query<Pair>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    let (first, second) = (find(&app, &session, &pair.first)?, find(&app, &session, &pair.second)?);
    let read = |report: Value| serde_json::from_value::<InspectionReport>(report).map(|report| report.properties);
    let differences =
        inspection::compare(&read(first.report).map_err(Error::from)?, &read(second.report).map_err(Error::from)?);
    Ok(Json(json!(differences)))
}

pub async fn devices(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    Ok(Json(json!({ "devices": store::devices::list(&app.db)?, "templates": device::templates() })))
}

#[derive(Deserialize)]
pub struct SaveDevice {
    name: String,
    config: Device,
}

pub async fn create_device(
    State(app): AppState,
    session: Session,
    Body(mut input): Body<SaveDevice>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    input.config.validate()?;
    let saved = store::devices::save(&app.db, None, &input.name, &json!(input.config));
    Ok(Json(json!(app.audited(session.name(), "device.create", &input.name, saved)?)))
}

pub async fn update_device(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(mut input): Body<SaveDevice>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    input.config.validate()?;
    let saved = store::devices::save(&app.db, Some(&id), &input.name, &json!(input.config));
    Ok(Json(json!(app.audited(session.name(), "device.update", &input.name, saved)?)))
}

pub async fn delete_device(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let name = store::devices::get(&app.db, &id)?.name;
    app.audited(session.name(), "device.delete", &name, store::devices::delete(&app.db, &id))?;
    Ok(Json(json!({})))
}

/// Check settings before or after saving them. Changes nothing.
pub async fn check_device(
    State(app): AppState,
    session: Session,
    Body(mut config): Body<Device>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    config.validate()?;
    Ok(Json(json!(app.check_device(&config).await?)))
}

#[derive(Deserialize)]
pub struct Subject {
    /// `null` stands for the direct connection.
    proxy_id: Option<String>,
}

pub async fn ip(State(app): AppState, session: Session, Body(subject): Body<Subject>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::InspectNetwork)?;
    Ok(Json(json!(app.inspect_ip(subject.proxy_id.as_deref()).await?)))
}

#[derive(Deserialize)]
pub struct Lookup {
    address: IpAddr,
}

pub async fn metadata(State(app): AppState, session: Session, Body(lookup): Body<Lookup>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::InspectNetwork)?;
    Ok(Json(json!(app.describe_ip(lookup.address).await?)))
}

pub async fn diagnostics(
    State(app): AppState,
    session: Session,
    Body(subject): Body<Subject>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::InspectNetwork)?;
    Ok(Json(json!(app.diagnose(subject.proxy_id.as_deref()).await?)))
}

pub async fn network_history(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::InspectNetwork)?;
    Ok(Json(json!(store::inspections::list_network(&app.db, HISTORY)?)))
}

pub async fn clear_network_history(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageSettings)?;
    let cleared = store::inspections::clear_network(&app.db);
    let count = app.audited(session.name(), "network.clear_history", "", cleared)?;
    Ok(Json(json!({ "deleted": count })))
}
