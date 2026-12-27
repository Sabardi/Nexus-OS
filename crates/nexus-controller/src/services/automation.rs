//! Scheduling and execution of automation workflows.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use nexus_browser::automation::{run as run_steps, Progress};
use nexus_core::{
    db::Db,
    now,
    store::{
        self,
        automation::{Run, Task},
    },
    Error, Result,
};
use serde_json::{json, Value};
use tokio::sync::{watch, Semaphore};
use tokio_util::sync::CancellationToken;

use super::{lock, profiles::Start, App};

const TICK: Duration = Duration::from_secs(5);
const RETRY_PAUSE: Duration = Duration::from_secs(5);
const PARALLEL_RUNS: usize = 2;

/// Handles to control a run from outside.
#[derive(Clone)]
struct Active {
    cancel: CancellationToken,
    paused: watch::Sender<bool>,
}

pub struct AutomationRuntime {
    active: Mutex<HashMap<String, Active>>,
    slots: Arc<Semaphore>,
}

impl Default for AutomationRuntime {
    fn default() -> Self {
        Self { active: Mutex::default(), slots: Arc::new(Semaphore::new(PARALLEL_RUNS)) }
    }
}

impl AutomationRuntime {
    pub fn cancel(&self, run_id: &str) -> Result<()> {
        lock(&self.active)
            .get(run_id)
            .map(|active| active.cancel.cancel())
            .ok_or_else(|| Error::conflict("this run is not active"))
    }

    /// Pause before the next step, or continue.
    pub fn pause(&self, run_id: &str, paused: bool) -> Result<()> {
        lock(&self.active)
            .get(run_id)
            .map(|active| {
                active.paused.send_replace(paused);
            })
            .ok_or_else(|| Error::conflict("this run is not active"))
    }

    pub fn is_paused(&self, run_id: &str) -> bool {
        lock(&self.active).get(run_id).is_some_and(|active| *active.paused.borrow())
    }

    pub fn cancel_all(&self) {
        lock(&self.active).values().for_each(|active| active.cancel.cancel());
    }

    pub fn active_count(&self) -> usize {
        lock(&self.active).len()
    }
}

/// Stores each log line at once, so the dashboard can follow a run.
struct RunLog {
    db: Db,
    run: Run,
    paused: watch::Receiver<bool>,
}

impl RunLog {
    fn save(&self) {
        if let Err(error) = store::automation::update_run(&self.db, &self.run) {
            tracing::error!(target: "nexus_automation", "could not store run progress: {error}");
        }
    }
}

impl Progress for RunLog {
    fn log(&mut self, message: String) {
        if let Value::Array(lines) = &mut self.run.log {
            lines.push(json!({ "at": now(), "message": message }));
        }
        self.save();
    }

    fn paused(&self) -> watch::Receiver<bool> {
        self.paused.clone()
    }
}

/// Ends after the given working time. Pauses do not count.
async fn time_limit(limit: Duration, paused: watch::Receiver<bool>) {
    let mut worked = Duration::ZERO;
    while worked < limit {
        let tick = Duration::from_millis(250).min(limit - worked);
        tokio::time::sleep(tick).await;
        if !*paused.borrow() {
            worked += tick;
        }
    }
}

enum Failure {
    TimedOut,
    Cancelled,
    Error(String),
}

impl App {
    pub fn run_dir(&self, run_id: &str) -> PathBuf {
        self.dir("automation").join(run_id)
    }

    pub fn start_run(self: &Arc<Self>, task_id: &str, trigger: &str) -> Result<Run> {
        let task = store::automation::get(&self.db, task_id)?;
        let run = store::automation::create_run(&self.db, task_id, trigger)?;
        let active = Active { cancel: CancellationToken::new(), paused: watch::Sender::new(false) };
        lock(&self.automation.active).insert(run.id.clone(), active.clone());
        tokio::spawn(self.clone().execute(task, run.clone(), active));
        Ok(run)
    }

    async fn execute(self: Arc<Self>, task: Task, run: Run, active: Active) {
        let cancel = active.cancel.clone();
        let run_id = run.id.clone();
        let mut log = RunLog { db: self.db.clone(), run, paused: active.paused.subscribe() };
        let slot = tokio::select! {
            () = cancel.cancelled() => None,
            slot = self.automation.slots.clone().acquire_owned() => slot.ok(),
        };
        let outcome =
            if slot.is_some() { self.attempts(&task, &mut log, &cancel).await } else { Err(Failure::Cancelled) };
        match outcome {
            Ok(result) => {
                log.run.status = "succeeded".into();
                log.run.result = Value::Object(result);
                log.run.error = None;
            }
            Err(failure) => {
                let (status, message) = match failure {
                    Failure::TimedOut => ("timed_out", format!("not finished within {} seconds", task.timeout_s)),
                    Failure::Cancelled => ("cancelled", "cancelled".into()),
                    Failure::Error(message) => ("failed", message),
                };
                log.run.status = status.into();
                log.run.error = Some(message.clone());
                if status != "cancelled" {
                    self.notify("warning", "automation", &format!("{}: {message}", task.name));
                }
            }
        }
        log.run.finished_at = Some(now());
        log.save();
        lock(&self.automation.active).remove(&run_id);
        tracing::info!(target: "nexus_automation", "workflow {} {}", task.name, log.run.status);
    }

    async fn attempts(
        &self,
        task: &Task,
        log: &mut RunLog,
        cancel: &CancellationToken,
    ) -> std::result::Result<serde_json::Map<String, Value>, Failure> {
        log.run.status = "running".into();
        let mut attempt = 0;
        loop {
            attempt += 1;
            log.run.attempt = attempt;
            log.log(format!("Attempt {attempt} of {}", task.retry_limit + 1));
            let failure = match self.attempt(task, log, cancel).await {
                Ok(result) => return Ok(result),
                Err(Failure::Cancelled) => return Err(Failure::Cancelled),
                Err(failure) => failure,
            };
            log.log(match &failure {
                Failure::Error(message) => format!("Failed: {message}"),
                _ => "Failed: time limit reached".into(),
            });
            if attempt > task.retry_limit {
                return Err(failure);
            }
            tokio::select! {
                () = cancel.cancelled() => return Err(Failure::Cancelled),
                () = tokio::time::sleep(RETRY_PAUSE) => {}
            }
        }
    }

    async fn attempt(
        &self,
        task: &Task,
        log: &mut RunLog,
        cancel: &CancellationToken,
    ) -> std::result::Result<serde_json::Map<String, Value>, Failure> {
        let error = |e: Error| Failure::Error(e.message);
        let profile = store::profiles::get(&self.db, &task.profile_id).map_err(error)?;
        let devtools = self
            .start_profile(&profile.id, Start { automated: true, headless: task.headless, ..Default::default() })
            .await
            .map_err(error)?
            .ok_or_else(|| Failure::Error("the browser is not ready for automation".into()))?;
        let artifacts = self.run_dir(&log.run.id);
        let limit = time_limit(Duration::from_secs(task.timeout_s.into()), log.paused());
        let work = run_steps(&devtools, &task.steps, &profile.settings.timezone, &artifacts, log);
        let outcome = tokio::select! {
            () = cancel.cancelled() => Err(Failure::Cancelled),
            () = limit => Err(Failure::TimedOut),
            result = work => result.map_err(Failure::Error),
        };
        // Always close the browser, whatever the outcome.
        self.profiles.stop(&profile.id).await.map_err(error)?;
        outcome
    }

    pub async fn scheduler_loop(self: Arc<Self>) {
        let mut ticks: u32 = 0;
        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => return,
                () = tokio::time::sleep(TICK) => {}
            }
            match store::automation::take_due(&self.db) {
                Ok(due) => {
                    for task_id in due {
                        if let Err(error) = self.start_run(&task_id, "schedule") {
                            tracing::error!(target: "nexus_automation", "scheduled run not started: {error}");
                        }
                    }
                }
                Err(error) => tracing::error!(target: "nexus_automation", "scheduler: {error}"),
            }
            // About once an hour, starting with the first tick.
            if ticks.is_multiple_of(720) {
                if let Err(error) = self.purge_old_runs() {
                    tracing::error!(target: "nexus_automation", "cleanup: {error}");
                }
            }
            ticks = ticks.wrapping_add(1);
        }
    }

    fn purge_old_runs(&self) -> Result<()> {
        store::inspections::purge(&self.db, self.settings()?.inspection_retention_days)?;
        for id in store::automation::purge_runs(&self.db, self.settings()?.run_retention_days)? {
            let dir = self.run_dir(&id);
            if dir.exists() {
                std::fs::remove_dir_all(dir)?;
            }
        }
        Ok(())
    }
}
