use rusqlite::params;
use serde::Serialize;

use crate::{db::Db, new_id, now, Result};

#[derive(Debug, Serialize)]
pub struct Notification {
    pub id: String,
    pub severity: String,
    pub source: String,
    pub message: String,
    pub created_at: String,
    pub read: bool,
}

/// Add an alert, unless the same one is still unread.
pub fn push(db: &Db, severity: &str, source: &str, message: &str) -> Result<()> {
    db.lock().execute(
        "INSERT INTO notifications (id, severity, source, message, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5 WHERE NOT EXISTS
           (SELECT 1 FROM notifications WHERE source = ?3 AND message = ?4 AND read_at IS NULL)",
        params![new_id(), severity, source, message, now()],
    )?;
    Ok(())
}

pub fn list(db: &Db, limit: usize) -> Result<Vec<Notification>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(
        "SELECT id, severity, source, message, created_at, read_at IS NOT NULL
         FROM notifications ORDER BY created_at DESC LIMIT ?1",
    )?;
    let rows = statement.query_map([limit as i64], |r| {
        Ok(Notification {
            id: r.get(0)?,
            severity: r.get(1)?,
            source: r.get(2)?,
            message: r.get(3)?,
            created_at: r.get(4)?,
            read: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn mark_all_read(db: &Db) -> Result<()> {
    db.lock().execute("UPDATE notifications SET read_at = ?1 WHERE read_at IS NULL", [now()])?;
    Ok(())
}
