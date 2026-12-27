//! Automation workflows and their run history.

use chrono::{Duration, Utc};
use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{clean_name, expect_change};
use crate::{db::Db, new_id, now, to_timestamp, Error, Result};

/// The complete set of things a workflow can do. There is deliberately no step
/// that runs a shell command or arbitrary JavaScript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    Goto { url: String },
    Wait { ms: u64 },
    WaitFor { selector: String },
    Click { selector: String },
    Type { selector: String, text: String },
    ExpectText { text: String },
    Extract { selector: String, name: String },
    Screenshot { name: String },
}

impl Step {
    fn validate(&self) -> Result<()> {
        let filled = |what: &str, value: &str| {
            if value.trim().is_empty() || value.len() > 4000 {
                return Err(Error::invalid(format!("{what} must be filled in")));
            }
            Ok(())
        };
        match self {
            Self::Goto { url } => {
                if !url.starts_with("https://") && !url.starts_with("http://") {
                    return Err(Error::invalid("the page address must begin with https:// or http://"));
                }
                filled("the page address", url)
            }
            Self::Wait { ms } if !(1..=600_000).contains(ms) => {
                Err(Error::invalid("a wait must be 1 to 600000 milliseconds"))
            }
            Self::Wait { .. } => Ok(()),
            Self::WaitFor { selector } | Self::Click { selector } | Self::Type { selector, .. } => {
                filled("the CSS selector", selector)
            }
            Self::ExpectText { text } => filled("the expected text", text),
            Self::Extract { selector, name } => {
                filled("the CSS selector", selector)?;
                filled("the result name", name)
            }
            Self::Screenshot { name } => filled("the screenshot name", name),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Task {
    pub id: String,
    pub name: String,
    pub profile_id: String,
    pub steps: Vec<Step>,
    pub headless: bool,
    pub timeout_s: u32,
    pub retry_limit: u32,
    pub interval_minutes: Option<u32>,
    pub enabled: bool,
    pub next_run_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TaskInput {
    pub name: String,
    pub profile_id: String,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub headless: bool,
    pub timeout_s: u32,
    #[serde(default)]
    pub retry_limit: u32,
    #[serde(default)]
    pub interval_minutes: Option<u32>,
    #[serde(default = "enabled")]
    pub enabled: bool,
}

fn enabled() -> bool {
    true
}

impl TaskInput {
    pub fn validate(&mut self) -> Result<()> {
        self.name = clean_name("the workflow name", &self.name)?;
        if self.steps.is_empty() || self.steps.len() > 200 {
            return Err(Error::invalid("a workflow needs 1 to 200 steps"));
        }
        for (index, step) in self.steps.iter().enumerate() {
            step.validate().map_err(|e| Error::invalid(format!("step {}: {}", index + 1, e.message)))?;
        }
        if !(5..=3600).contains(&self.timeout_s) || self.retry_limit > 10 {
            return Err(Error::invalid("the timeout must be 5 to 3600 seconds, with at most 10 retries"));
        }
        if self.interval_minutes.is_some_and(|m| !(1..=43_200).contains(&m)) {
            return Err(Error::invalid("the schedule must be 1 to 43200 minutes"));
        }
        Ok(())
    }

    fn next_run(&self) -> Option<String> {
        self.interval_minutes.filter(|_| self.enabled).map(after_minutes)
    }
}

fn after_minutes(minutes: u32) -> String {
    to_timestamp(Utc::now() + Duration::minutes(i64::from(minutes)))
}

const TASK_COLUMNS: &str = "id, name, profile_id, steps, headless, timeout_s, retry_limit, interval_minutes,
    enabled, next_run_at, created_at";

fn read_task(row: &Row) -> rusqlite::Result<Task> {
    let steps: String = row.get(3)?;
    Ok(Task {
        id: row.get(0)?,
        name: row.get(1)?,
        profile_id: row.get(2)?,
        steps: serde_json::from_str(&steps)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e)))?,
        headless: row.get(4)?,
        timeout_s: row.get(5)?,
        retry_limit: row.get(6)?,
        interval_minutes: row.get(7)?,
        enabled: row.get(8)?,
        next_run_at: row.get(9)?,
        created_at: row.get(10)?,
    })
}

pub fn list(db: &Db) -> Result<Vec<Task>> {
    let connection = db.lock();
    let mut statement =
        connection.prepare_cached(&format!("SELECT {TASK_COLUMNS} FROM automation_tasks ORDER BY name"))?;
    let rows = statement.query_map([], read_task)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(db: &Db, id: &str) -> Result<Task> {
    db.lock()
        .query_row(&format!("SELECT {TASK_COLUMNS} FROM automation_tasks WHERE id = ?1"), [id], read_task)
        .optional()?
        .ok_or_else(|| Error::not_found("workflow"))
}

pub fn save(db: &Db, id: Option<&str>, input: &TaskInput) -> Result<Task> {
    let new = id.map_or_else(new_id, str::to_owned);
    let changed = db.lock().execute(
        if id.is_none() {
            "INSERT INTO automation_tasks (id, name, profile_id, steps, headless, timeout_s, retry_limit,
               interval_minutes, enabled, next_run_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
        } else {
            "UPDATE automation_tasks SET name = ?2, profile_id = ?3, steps = ?4, headless = ?5, timeout_s = ?6,
               retry_limit = ?7, interval_minutes = ?8, enabled = ?9, next_run_at = ?10
             WHERE id = ?1 AND ?11 IS NOT NULL"
        },
        params![
            new,
            input.name,
            input.profile_id,
            serde_json::to_string(&input.steps)?,
            input.headless,
            input.timeout_s,
            input.retry_limit,
            input.interval_minutes,
            input.enabled,
            input.next_run(),
            now()
        ],
    )?;
    expect_change(changed, "workflow")?;
    get(db, &new)
}

pub fn delete(db: &Db, id: &str) -> Result<()> {
    let changed = db.lock().execute("DELETE FROM automation_tasks WHERE id = ?1", [id])?;
    expect_change(changed, "workflow")
}

/// Scheduled workflows that are due. Their next run is moved forward at once,
/// so a slow run is never started twice.
pub fn take_due(db: &Db) -> Result<Vec<String>> {
    db.transaction(|tx| {
        let mut statement = tx.prepare(
            "SELECT id, interval_minutes FROM automation_tasks
             WHERE enabled = 1 AND interval_minutes IS NOT NULL AND next_run_at <= ?1",
        )?;
        let due: Vec<(String, u32)> =
            statement.query_map([now()], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        for (id, minutes) in &due {
            tx.execute("UPDATE automation_tasks SET next_run_at = ?2 WHERE id = ?1", [id, &after_minutes(*minutes)])?;
        }
        Ok(due.into_iter().map(|(id, _)| id).collect())
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct Run {
    pub id: String,
    pub task_id: String,
    pub task_name: String,
    pub trigger: String,
    pub status: String,
    pub attempt: u32,
    pub log: Value,
    pub result: Value,
    pub error: Option<String>,
    pub created_at: String,
    pub finished_at: Option<String>,
}

const RUN_QUERY: &str = "SELECT r.id, r.task_id, t.name, r.trigger, r.status, r.attempt, r.log, r.result, r.error,
    r.created_at, r.finished_at FROM automation_runs r JOIN automation_tasks t ON t.id = r.task_id";

fn read_run(row: &Row) -> rusqlite::Result<Run> {
    let json = |text: String| serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok(Run {
        id: row.get(0)?,
        task_id: row.get(1)?,
        task_name: row.get(2)?,
        trigger: row.get(3)?,
        status: row.get(4)?,
        attempt: row.get(5)?,
        log: json(row.get(6)?),
        result: json(row.get(7)?),
        error: row.get(8)?,
        created_at: row.get(9)?,
        finished_at: row.get(10)?,
    })
}

pub fn create_run(db: &Db, task_id: &str, trigger: &str) -> Result<Run> {
    let id = new_id();
    db.lock().execute(
        "INSERT INTO automation_runs (id, task_id, trigger, status, created_at) VALUES (?1, ?2, ?3, 'queued', ?4)",
        params![id, task_id, trigger, now()],
    )?;
    get_run(db, &id)
}

pub fn get_run(db: &Db, id: &str) -> Result<Run> {
    db.lock()
        .query_row(&format!("{RUN_QUERY} WHERE r.id = ?1"), [id], read_run)
        .optional()?
        .ok_or_else(|| Error::not_found("run"))
}

pub fn runs(db: &Db, limit: usize) -> Result<Vec<Run>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(&format!("{RUN_QUERY} ORDER BY r.created_at DESC LIMIT ?1"))?;
    let rows = statement.query_map([limit as i64], read_run)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn update_run(db: &Db, run: &Run) -> Result<()> {
    db.lock().execute(
        "UPDATE automation_runs SET status = ?2, attempt = ?3, log = ?4, result = ?5, error = ?6, finished_at = ?7
         WHERE id = ?1",
        params![
            run.id,
            run.status,
            run.attempt,
            run.log.to_string(),
            run.result.to_string(),
            run.error,
            run.finished_at
        ],
    )?;
    Ok(())
}

/// Close runs that were cut off when NEXUS last stopped.
pub fn close_interrupted(db: &Db) -> Result<usize> {
    Ok(db.lock().execute(
        "UPDATE automation_runs SET status = 'failed', error = 'interrupted because NEXUS stopped', finished_at = ?1
         WHERE status IN ('queued', 'running')",
        [now()],
    )?)
}

/// Remove finished runs older than the retention period and return their ids.
pub fn purge_runs(db: &Db, days: u32) -> Result<Vec<String>> {
    let limit = to_timestamp(Utc::now() - Duration::days(i64::from(days)));
    let connection = db.lock();
    let mut statement = connection
        .prepare("DELETE FROM automation_runs WHERE finished_at IS NOT NULL AND finished_at < ?1 RETURNING id")?;
    let ids = statement.query_map([limit], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{environments, profiles};

    fn task_input(profile_id: &str) -> TaskInput {
        serde_json::from_value(serde_json::json!({
            "name": "check", "profile_id": profile_id, "timeout_s": 30, "interval_minutes": 1,
            "steps": [{"action": "goto", "url": "https://example.com"}]
        }))
        .unwrap()
    }

    #[test]
    fn steps_are_a_closed_set() {
        for bad in [
            serde_json::json!({"action": "shell", "command": "whoami"}),
            serde_json::json!({"action": "goto", "url": "x", "extra": 1}),
        ] {
            assert!(serde_json::from_value::<Step>(bad).is_err());
        }
        let mut input = task_input("p");
        input.steps = vec![Step::Goto { url: "file:///etc/passwd".into() }];
        assert!(input.validate().unwrap_err().message.starts_with("step 1"));
    }

    #[test]
    fn due_tasks_are_taken_once() {
        let db = Db::in_memory().unwrap();
        let environment = environments::create(
            &db,
            &environments::EnvironmentInput {
                name: "e".into(),
                description: String::new(),
                policy: environments::RoutePolicy::ManualDirect,
                proxy_id: None,
                failover_proxy_id: None,
            },
        )
        .unwrap();
        let profile = profiles::create(
            &db,
            &profiles::ProfileInput {
                environment_id: environment.id,
                name: "p".into(),
                proxy_id: None,
                settings: Default::default(),
                notes: String::new(),
                tags: Vec::new(),
                device_id: None,
            },
        )
        .unwrap();
        let task = save(&db, None, &task_input(&profile.id)).unwrap();
        assert!(take_due(&db).unwrap().is_empty());
        db.lock().execute("UPDATE automation_tasks SET next_run_at = '2000'", []).unwrap();
        assert_eq!(take_due(&db).unwrap(), vec![task.id.clone()]);
        assert!(take_due(&db).unwrap().is_empty());

        create_run(&db, &task.id, "manual").unwrap();
        assert_eq!(close_interrupted(&db).unwrap(), 1);
        assert_eq!(runs(&db, 5).unwrap()[0].status, "failed");
        assert!(purge_runs(&db, 1).unwrap().is_empty());
    }
}
