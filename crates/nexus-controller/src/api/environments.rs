use axum::{
    extract::{Path, State},
    Json,
};
use nexus_core::{
    rbac::Permission,
    store::{
        self,
        environments::{Environment, EnvironmentInput, RoutePolicy},
        profiles::{ProfileInput, ProfileSettings},
    },
    Error, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{ApiResult, AppState, Body, Session};
use crate::{services::profiles::Start, App};

pub fn view(app: &App, environment: &Environment) -> Result<Value> {
    let profiles = store::profiles::list(&app.db, Some(&environment.id))?;
    let running = profiles.iter().filter(|p| app.profiles.status(&p.id).state == "running").count();
    let memory: u64 = profiles.iter().filter_map(|p| app.monitor.profile_memory(&p.id)).sum();
    let mut value = json!(environment);
    value["profile_count"] = json!(profiles.len());
    value["running_count"] = json!(running);
    value["memory"] = json!(memory);
    value["problems"] = json!(app.environment_problems(environment)?);
    Ok(value)
}

pub async fn list(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    let environments = session.environments(&app)?;
    Ok(Json(environments.iter().map(|e| view(&app, e)).collect::<Result<Vec<_>>>()?.into()))
}

#[derive(Deserialize)]
pub struct Create {
    environment: EnvironmentInput,
    /// Also create a first browser profile with this name.
    #[serde(default)]
    first_profile: Option<String>,
}

pub async fn create(State(app): AppState, session: Session, Body(mut input): Body<Create>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    input.environment.validate()?;
    let mut profile = input.first_profile.map(|name| ProfileInput {
        environment_id: String::new(),
        name,
        proxy_id: None,
        settings: ProfileSettings::default(),
        notes: String::new(),
        tags: Vec::new(),
        device_id: None,
    });
    if let Some(profile) = &mut profile {
        profile.validate()?;
    }
    let created = store::environments::create(&app.db, &input.environment).and_then(|environment| {
        if let Some(mut profile) = profile {
            profile.environment_id.clone_from(&environment.id);
            store::profiles::create(&app.db, &profile)?;
        }
        Ok(environment)
    });
    let environment = app.audited(session.name(), "environment.create", &input.environment.name, created)?;
    Ok(Json(view(&app, &environment)?))
}

pub async fn update(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(mut input): Body<EnvironmentInput>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    input.validate()?;
    // A running browser keeps the route it started with, so a silent change would mislead.
    let profiles = store::profiles::list(&app.db, Some(&id))?;
    if profiles.iter().any(|p| app.profiles.status(&p.id).state != "stopped") {
        return Err(Error::conflict("close the running browsers of this environment first").into());
    }
    let updated = store::environments::update(&app.db, &id, &input);
    let environment = app.audited(session.name(), "environment.update", &input.name, updated)?;
    Ok(Json(view(&app, &environment)?))
}

#[derive(Deserialize)]
pub struct Delete {
    #[serde(default)]
    pub purge: bool,
}

pub async fn delete(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Delete>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let name = store::environments::get(&app.db, &id)?.name;
    let action = if input.purge { "environment.delete_with_data" } else { "environment.delete" };
    app.audited(session.name(), action, &name, app.delete_environment(&id, input.purge))?;
    Ok(Json(json!({})))
}

/// Start every stopped profile. Reports each failure instead of stopping at the first.
pub async fn start(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProfiles)?;
    session.environment(&app, &id)?;
    let mut errors = Vec::new();
    let mut started = 0;
    for profile in store::profiles::list(&app.db, Some(&id))? {
        if app.profiles.status(&profile.id).state == "running" {
            continue;
        }
        let result = app.start_profile(&profile.id, Start::default()).await;
        match app.audited(session.name(), "profile.start", &profile.name, result) {
            Ok(_) => started += 1,
            Err(error) => errors.push(format!("{}: {error}", profile.name)),
        }
    }
    Ok(Json(json!({ "started": started, "errors": errors })))
}

pub async fn stop(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunProfiles)?;
    session.environment(&app, &id)?;
    for profile in store::profiles::list(&app.db, Some(&id))? {
        if app.profiles.status(&profile.id).state == "running" {
            let stopped = app.profiles.stop(&profile.id).await;
            app.audited(session.name(), "profile.stop", &profile.name, stopped)?;
        }
    }
    Ok(Json(json!({})))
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
    let cloned = clone_environment(&app, &id, &input).await;
    let environment = app.audited(session.name(), "environment.clone", &input.name, cloned)?;
    Ok(Json(view(&app, &environment)?))
}

async fn clone_environment(app: &App, id: &str, input: &Clone) -> Result<Environment> {
    let source = store::environments::get(&app.db, id)?;
    let mut copy = EnvironmentInput {
        name: input.name.clone(),
        description: source.description,
        policy: source.policy,
        proxy_id: source.proxy_id,
        failover_proxy_id: source.failover_proxy_id,
    };
    copy.validate()?;
    let environment = store::environments::create(&app.db, &copy)?;
    for profile in store::profiles::list(&app.db, Some(id))? {
        let cloned = app.clone_profile(&profile.id, &profile.name, Some(&environment.id), input.copy_data).await;
        if let Err(error) = cloned {
            // Leave no half-finished copy behind.
            app.delete_environment(&environment.id, true)?;
            return Err(error);
        }
    }
    Ok(environment)
}

/// Portable configuration. Contains no cookies, passwords or proxy addresses.
#[derive(Serialize, Deserialize)]
pub struct ExportFile {
    format: String,
    name: String,
    description: String,
    profiles: Vec<ExportedProfile>,
}

#[derive(Serialize, Deserialize)]
struct ExportedProfile {
    name: String,
    settings: ProfileSettings,
    notes: String,
}

const FORMAT: &str = "nexus-environment-v1";

pub async fn export(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<ExportFile>> {
    session.require(&app, Permission::ManageEnvironments)?;
    let environment = store::environments::get(&app.db, &id)?;
    let profiles = store::profiles::list(&app.db, Some(&id))?;
    app.audited(session.name(), "environment.export", &environment.name, Ok(()))?;
    Ok(Json(ExportFile {
        format: FORMAT.into(),
        name: environment.name,
        description: environment.description,
        profiles: profiles
            .into_iter()
            .map(|p| ExportedProfile { name: p.name, settings: p.settings, notes: p.notes })
            .collect(),
    }))
}

#[derive(Deserialize)]
pub struct Import {
    file: ExportFile,
    /// Routing is never imported; the user chooses it for this computer.
    policy: RoutePolicy,
    #[serde(default)]
    proxy_id: Option<String>,
}

pub async fn import(State(app): AppState, session: Session, Body(input): Body<Import>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageEnvironments)?;
    if input.file.format != FORMAT {
        return Err(Error::invalid("this is not a NEXUS environment file").into());
    }
    let mut environment = EnvironmentInput {
        name: input.file.name,
        description: input.file.description,
        policy: input.policy,
        proxy_id: input.proxy_id,
        failover_proxy_id: None,
    };
    environment.validate()?;
    let mut profiles = Vec::new();
    for profile in input.file.profiles {
        let mut profile = ProfileInput {
            environment_id: String::new(),
            name: profile.name,
            proxy_id: None,
            settings: profile.settings,
            notes: profile.notes,
            tags: Vec::new(),
            device_id: None,
        };
        profile.validate()?;
        profiles.push(profile);
    }
    let imported = store::environments::create(&app.db, &environment).and_then(|created| {
        for mut profile in profiles {
            profile.environment_id.clone_from(&created.id);
            if let Err(error) = store::profiles::create(&app.db, &profile) {
                store::environments::delete(&app.db, &created.id)?;
                return Err(error);
            }
        }
        Ok(created)
    });
    let created = app.audited(session.name(), "environment.import", &environment.name, imported)?;
    Ok(Json(view(&app, &created)?))
}
