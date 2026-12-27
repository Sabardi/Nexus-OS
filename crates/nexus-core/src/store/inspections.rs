//! History of browser and network inspections.

use chrono::{Duration, Utc};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use serde_json::Value;

use super::expect_change;
use crate::{db::Db, new_id, now, to_timestamp, Error, Result};

#[derive(Debug, Clone, Serialize)]
pub struct BrowserInspection {
    pub id: String,
    pub profile_id: Option<String>,
    pub title: String,
    pub score: Option<u8>,
    pub created_at: String,
    /// Left out of lists.
    #[serde(skip_serializing_if = "Value::is_null")]
    pub report: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetworkInspection {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub report: Value,
    pub created_at: String,
}

pub fn add_browser(
    db: &Db,
    profile_id: &str,
    title: &str,
    score: Option<u8>,
    report: &Value,
) -> Result<BrowserInspection> {
    let id = new_id();
    db.lock().execute(
        "INSERT INTO browser_inspections (id, profile_id, title, score, report, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, profile_id, title, score, report.to_string(), now()],
    )?;
    get_browser(db, &id)
}

pub fn get_browser(db: &Db, id: &str) -> Result<BrowserInspection> {
    db.lock()
        .query_row(
            "SELECT id, profile_id, title, score, created_at, report FROM browser_inspections WHERE id = ?1",
            [id],
            |r| {
                let report: String = r.get(5)?;
                Ok(BrowserInspection {
                    id: r.get(0)?,
                    profile_id: r.get(1)?,
                    title: r.get(2)?,
                    score: r.get(3)?,
                    created_at: r.get(4)?,
                    report: serde_json::from_str(&report).unwrap_or_default(),
                })
            },
        )
        .optional()?
        .ok_or_else(|| Error::not_found("inspection"))
}

pub fn list_browser(db: &Db, limit: usize) -> Result<Vec<BrowserInspection>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(
        "SELECT id, profile_id, title, score, created_at FROM browser_inspections ORDER BY created_at DESC LIMIT ?1",
    )?;
    let rows = statement
        .query_map([limit as i64], |r| {
            Ok(BrowserInspection {
                id: r.get(0)?,
                profile_id: r.get(1)?,
                title: r.get(2)?,
                score: r.get(3)?,
                created_at: r.get(4)?,
                report: Value::Null,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn delete_browser(db: &Db, id: &str) -> Result<()> {
    let changed = db.lock().execute("DELETE FROM browser_inspections WHERE id = ?1", [id])?;
    expect_change(changed, "inspection")
}

pub fn add_network(db: &Db, kind: &str, title: &str, report: &Value) -> Result<()> {
    db.lock().execute(
        "INSERT INTO network_inspections (id, kind, title, report, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![new_id(), kind, title, report.to_string(), now()],
    )?;
    Ok(())
}

pub fn list_network(db: &Db, limit: usize) -> Result<Vec<NetworkInspection>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(
        "SELECT id, kind, title, report, created_at FROM network_inspections ORDER BY created_at DESC LIMIT ?1",
    )?;
    let rows = statement
        .query_map([limit as i64], |r| {
            let report: String = r.get(3)?;
            Ok(NetworkInspection {
                id: r.get(0)?,
                kind: r.get(1)?,
                title: r.get(2)?,
                report: serde_json::from_str(&report).unwrap_or_default(),
                created_at: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn clear_network(db: &Db) -> Result<usize> {
    Ok(db.lock().execute("DELETE FROM network_inspections", [])?)
}

/// Remove inspections older than the retention time.
pub fn purge(db: &Db, days: u32) -> Result<()> {
    let limit = to_timestamp(Utc::now() - Duration::days(days.into()));
    let connection = db.lock();
    connection.execute("DELETE FROM browser_inspections WHERE created_at < ?1", [&limit])?;
    connection.execute("DELETE FROM network_inspections WHERE created_at < ?1", [&limit])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_inspections_are_removed() {
        let db = Db::in_memory().unwrap();
        add_network(&db, "ip", "direct", &json!({})).unwrap();
        purge(&db, 1).unwrap();
        assert_eq!(list_network(&db, 10).unwrap().len(), 1);
        db.lock().execute("UPDATE network_inspections SET created_at = '2020-01-01T00:00:00.000Z'", []).unwrap();
        purge(&db, 1).unwrap();
        assert!(list_network(&db, 10).unwrap().is_empty());
    }
}
