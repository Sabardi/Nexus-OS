use axum::{
    extract::{Path, State},
    http::header,
    response::IntoResponse,
    Json,
};
use nexus_core::{
    rbac::Permission,
    store::{
        self,
        automation::{Step, Task, TaskInput},
    },
    Error,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{ApiResult, AppState, Body, Session};
use crate::App;

/// Typed text can hold passwords, so people who cannot edit workflows do not see it.
fn view(session: &Session, mut task: Task) -> Task {
    if !session.user.allows(Permission::ManageAutomation) {
        for step in &mut task.steps {
            if let Step::Type { text, .. } = step {
                *text = "••••••".into();
            }
        }
    }
    task
}

/// Workflows of the profiles that the person can use.
fn visible(app: &App, session: &Session) -> ApiResult<Vec<Task>> {
    let mut tasks = store::automation::list(&app.db)?;
    if session.user.is_restricted() {
        let profiles = session.profiles(app)?;
        tasks.retain(|task| profiles.iter().any(|profile| profile.id == task.profile_id));
    }
    Ok(tasks)
}

fn task(app: &App, session: &Session, id: &str) -> ApiResult<Task> {
    let task = store::automation::get(&app.db, id)?;
    session.profile(app, &task.profile_id)?;
    Ok(task)
}

pub async fn list(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    let tasks: Vec<_> = visible(&app, &session)?.into_iter().map(|task| view(&session, task)).collect();
    Ok(Json(json!(tasks)))
}

pub async fn create(
    State(app): AppState,
    session: Session,
    Body(mut input): Body<TaskInput>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageAutomation)?;
    input.validate()?;
    let created = store::automation::save(&app.db, None, &input);
    Ok(Json(json!(app.audited(session.name(), "automation.create", &input.name, created)?)))
}

pub async fn update(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(mut input): Body<TaskInput>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageAutomation)?;
    input.validate()?;
    let updated = store::automation::save(&app.db, Some(&id), &input);
    Ok(Json(json!(app.audited(session.name(), "automation.update", &input.name, updated)?)))
}

pub async fn delete(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::ManageAutomation)?;
    let name = store::automation::get(&app.db, &id)?.name;
    let busy = store::automation::runs(&app.db, 200)?
        .iter()
        .any(|run| run.task_id == id && matches!(run.status.as_str(), "queued" | "running"));
    if busy {
        return Err(Error::conflict("wait for the current run to end, or cancel it").into());
    }
    app.audited(session.name(), "automation.delete", &name, store::automation::delete(&app.db, &id))?;
    Ok(Json(json!({})))
}

pub async fn run(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunAutomation)?;
    let name = task(&app, &session, &id)?.name;
    let started = app.start_run(&id, "manual");
    Ok(Json(json!(app.audited(session.name(), "automation.run", &name, started)?)))
}

pub async fn runs(State(app): AppState, session: Session) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::View)?;
    let mut runs = store::automation::runs(&app.db, 50)?;
    if session.user.is_restricted() {
        let tasks = visible(&app, &session)?;
        runs.retain(|run| tasks.iter().any(|task| task.id == run.task_id));
    }
    let view = |run: &store::automation::Run| {
        let mut value = json!(run);
        value["paused"] = json!(app.automation.is_paused(&run.id));
        value
    };
    Ok(Json(runs.iter().map(view).collect()))
}

#[derive(Deserialize)]
pub struct Pause {
    paused: bool,
}

/// Pause before the next step, or continue.
pub async fn pause(
    State(app): AppState,
    session: Session,
    Path(id): Path<String>,
    Body(input): Body<Pause>,
) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunAutomation)?;
    let run = store::automation::get_run(&app.db, &id)?;
    task(&app, &session, &run.task_id)?;
    let action = if input.paused { "automation.pause" } else { "automation.resume" };
    app.audited(session.name(), action, &run.task_name, app.automation.pause(&id, input.paused))?;
    Ok(Json(json!({})))
}

pub async fn cancel(State(app): AppState, session: Session, Path(id): Path<String>) -> ApiResult<Json<Value>> {
    session.require(&app, Permission::RunAutomation)?;
    let run = store::automation::get_run(&app.db, &id)?;
    task(&app, &session, &run.task_id)?;
    app.audited(session.name(), "automation.cancel", &run.task_name, app.automation.cancel(&id))?;
    Ok(Json(json!({})))
}

pub async fn file(
    State(app): AppState,
    session: Session,
    Path((id, file)): Path<(String, String)>,
) -> ApiResult<impl IntoResponse> {
    session.require(&app, Permission::View)?;
    let run = store::automation::get_run(&app.db, &id)?;
    task(&app, &session, &run.task_id)?;
    // Serve only names that the run itself recorded.
    let known = run.result.as_object().is_some_and(|results| results.values().any(|r| r["screenshot"] == file));
    if !known {
        return Err(Error::not_found("file").into());
    }
    let image = std::fs::read(app.run_dir(&run.id).join(file))?;
    Ok(([(header::CONTENT_TYPE, "image/png")], image))
}
