use axum::{
    extract::{Path, State},
    Json,
};
use nexus_core::{
    rbac::Permission,
    store::{
        self,
        profiles::{Profile, ProfileInput},
    },
    Error,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{environments::Delete, ApiResult, AppState, Body, Session};
use crate::{services::profiles::Start, App};

pub fn view(app: &App, profile: &Profile) -> Value {
    let mut value = json!(profile);
    value["status"] = json!(app.profiles.status(&profile.id));
    value["memory"] = json!(app.monitor.profile_memory(&profile.id));
    value
}

pub async fn list(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    Ok(Json(session.profiles(&app)?.iter().map(|p| view(&app, p)).collect()))
}

pub async fn create(
    State(app): AppState,
    session: Session,
    Body(mut input): Body<ProfileInput>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    input.validate()?;
    let created = store::profiles::create(&app.db, &input);
    let profile = app.audited(session.name(), "profile.create", &input.name, created)?;
    Ok(Json(view(&app, &profile)))
}

#[derive(Deserialize)]
pub struct CreateMany {
    profile: ProfileInput,
    count: usize,
    /// Profile whose browser data every new profile starts with.
    #[serde(default)]
    copy_from: Option<String>,
}

pub async fn create_many(
    State(app): AppState,
    session: Session,
    Body(input): Body<CreateMany>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let created = app.create_profiles(&input.profile, input.count, input.copy_from.as_deref()).await;
    let target = format!("{} x{}", input.profile.name, input.count);
    let profiles = app.audited(session.name(), "profile.create", &target, created)?;
    Ok(Json(json!({ "created": profiles.len() })))
}

pub async fn update(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(mut input): Body<ProfileInput>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    input.validate()?;
    if app.profiles.status(&id).state != "stopped" {
        return Err(Error::conflict("close the browser of this profile first").into());
    }
    let updated = store::profiles::update(&app.db, &id, &input);
    let profile = app.audited(session.name(), "profile.update", &input.name, updated)?;
    Ok(Json(view(&app, &profile)))
}

pub async fn delete(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Delete>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let name = store::profiles::get(&app.db, &id)?.name;
    let action = if input.purge { "profile.delete_with_data" } else { "profile.delete" };
    app.audited(session.name(), action, &name, app.delete_profile(&id, input.purge))?;
    Ok(Json(json!({})))
}

pub async fn start(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProfiles)?;
    let profile = session.profile(&app, &id)?;
    let started = app.start_profile(&id, Start::default()).await;
    app.audited(session.name(), "profile.start", &profile.name, started)?;
    Ok(Json(view(&app, &store::profiles::get(&app.db, &id)?)))
}

/// Open the browser with the device settings of the profile, for testing websites.
pub async fn start_device(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProfiles)?;
    let profile = session.profile(&app, &id)?;
    let device = app.device_of(&profile)?.ok_or_else(|| Error::invalid("this profile has no device settings"))?;
    let started = app.start_profile(&id, Start { device: Some(device), ..Default::default() }).await;
    app.audited(session.name(), "profile.device_test", &profile.name, started)?;
    Ok(Json(view(&app, &store::profiles::get(&app.db, &id)?)))
}

pub async fn stop(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProfiles)?;
    let profile = session.profile(&app, &id)?;
    let stopped = app.profiles.stop(&id).await;
    app.audited(session.name(), "profile.stop", &profile.name, stopped)?;
    Ok(Json(view(&app, &profile)))
}

#[derive(Deserialize)]
pub struct Clone {
    name: String,
    #[serde(default)]
    copy_data: bool,
}

pub async fn clone(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Clone>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let cloned = app.clone_profile(&id, &input.name, None, input.copy_data).await;
    let profile = app.audited(session.name(), "profile.clone", &input.name, cloned)?;
    Ok(Json(view(&app, &profile)))
}

pub async fn backups(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    session.profile(&app, &id)?;
    Ok(Json(json!(app.backups(&id)?)))
}

pub async fn backup(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let name = store::profiles::get(&app.db, &id)?.name;
    let result = app.backup_profile(&id).await;
    Ok(Json(json!(app.audited(session.name(), "profile.backup", &name, result)?)))
}

#[derive(Deserialize)]
pub struct Restore {
    file: String,
}

pub async fn restore(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Restore>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let name = store::profiles::get(&app.db, &id)?.name;
    let result = app.restore_profile(&id, &input.file).await;
    app.audited(session.name(), "profile.restore", &name, result)?;
    Ok(Json(json!({})))
}
