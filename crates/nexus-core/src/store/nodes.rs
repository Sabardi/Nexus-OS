//! Remote computers that run the NEXUS agent.

use chrono::{Duration, Utc};
use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;
use serde_json::Value;

use super::{clean_name, expect_change};
use crate::{auth::token_hash, db::Db, new_id, now, secrets::random_token, to_timestamp, Error, ErrorKind, Result};

/// A node is shown as offline after this many seconds without a heartbeat.
pub const OFFLINE_AFTER_S: i64 = 45;
const COMMAND_LIFETIME_MIN: i64 = 5;

#[derive(Debug, Clone, Serialize)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub os: String,
    pub agent_version: String,
    #[serde(skip)]
    pub public_key: String,
    pub capabilities: Value,
    pub metrics: Option<Value>,
    pub online: bool,
    pub created_at: String,
    pub last_heartbeat_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct NodeCommand {
    pub id: String,
    pub node_id: String,
    pub action: String,
    pub target: Option<String>,
    pub status: String,
    pub result: Option<Value>,
    pub created_by: String,
    pub created_at: String,
    pub finished_at: Option<String>,
}

const COLUMNS: &str = "id, name, os, agent_version, public_key, capabilities, metrics, created_at, last_heartbeat_at";

fn json(text: Option<String>) -> Option<Value> {
    text.and_then(|t| serde_json::from_str(&t).ok())
}

fn read(row: &Row) -> rusqlite::Result<Node> {
    let last: Option<String> = row.get(8)?;
    let limit = to_timestamp(Utc::now() - Duration::seconds(OFFLINE_AFTER_S));
    Ok(Node {
        id: row.get(0)?,
        name: row.get(1)?,
        os: row.get(2)?,
        agent_version: row.get(3)?,
        public_key: row.get(4)?,
        capabilities: json(row.get(5)?).unwrap_or_default(),
        metrics: json(row.get(6)?),
        online: last.as_ref().is_some_and(|at| *at > limit),
        created_at: row.get(7)?,
        last_heartbeat_at: last,
    })
}

pub fn create_token(db: &Db, created_by: &str, minutes: i64) -> Result<String> {
    let token = random_token();
    db.lock().execute(
        "INSERT INTO enrollment_tokens (token_hash, created_by, expires_at) VALUES (?1, ?2, ?3)",
        params![token_hash(&token), created_by, to_timestamp(Utc::now() + Duration::minutes(minutes))],
    )?;
    Ok(token)
}

pub struct Enrollment<'a> {
    pub name: &'a str,
    pub os: &'a str,
    pub agent_version: &'a str,
    pub public_key: &'a str,
    pub capabilities: &'a Value,
}

/// Redeem a single-use token and register the node in one transaction.
pub fn enroll(db: &Db, token: &str, node: &Enrollment) -> Result<Node> {
    let name = clean_name("the node name", node.name)?;
    let id = new_id();
    db.transaction(|tx| {
        let used = tx.execute(
            "DELETE FROM enrollment_tokens WHERE token_hash = ?1 AND expires_at > ?2",
            [token_hash(token), now()],
        )?;
        if used == 0 {
            return Err(Error::new(ErrorKind::Unauthorized, "the enrollment token is invalid or has expired"));
        }
        tx.execute(
            "INSERT INTO nodes (id, name, os, agent_version, public_key, capabilities, created_at, last_heartbeat_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![id, name, node.os, node.agent_version, node.public_key, node.capabilities.to_string(), now()],
        )?;
        Ok(())
    })?;
    get(db, &id)
}

pub fn list(db: &Db) -> Result<Vec<Node>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(&format!("SELECT {COLUMNS} FROM nodes ORDER BY name"))?;
    let rows = statement.query_map([], read)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(db: &Db, id: &str) -> Result<Node> {
    db.lock()
        .query_row(&format!("SELECT {COLUMNS} FROM nodes WHERE id = ?1"), [id], read)
        .optional()?
        .ok_or_else(|| Error::not_found("node"))
}

pub fn heartbeat(db: &Db, id: &str, agent_version: &str, capabilities: &Value, metrics: &Value) -> Result<()> {
    let changed = db.lock().execute(
        "UPDATE nodes SET last_heartbeat_at = ?2, agent_version = ?3, capabilities = ?4, metrics = ?5 WHERE id = ?1",
        params![id, now(), agent_version, capabilities.to_string(), metrics.to_string()],
    )?;
    expect_change(changed, "node")
}

pub fn delete(db: &Db, id: &str) -> Result<()> {
    let changed = db.lock().execute("DELETE FROM nodes WHERE id = ?1", [id])?;
    expect_change(changed, "node")
}

pub fn queue_command(
    db: &Db,
    node_id: &str,
    action: &str,
    target: Option<&str>,
    created_by: &str,
) -> Result<NodeCommand> {
    let id = new_id();
    db.lock().execute(
        "INSERT INTO node_commands (id, node_id, action, status, created_by, created_at, target)
         VALUES (?1, ?2, ?3, 'queued', ?4, ?5, ?6)",
        params![id, node_id, action, created_by, now(), target],
    )?;
    commands(db, node_id, 100)?.into_iter().find(|c| c.id == id).ok_or_else(|| Error::not_found("command"))
}

/// Hand out queued commands once. Commands nobody answered in time expire.
pub fn take_commands(db: &Db, node_id: &str) -> Result<Vec<(String, String, Option<String>)>> {
    db.transaction(|tx| {
        tx.execute(
            "UPDATE node_commands SET status = 'expired', finished_at = ?2
             WHERE node_id = ?1 AND status IN ('queued', 'sent') AND created_at < ?3",
            params![node_id, now(), to_timestamp(Utc::now() - Duration::minutes(COMMAND_LIFETIME_MIN))],
        )?;
        let mut statement = tx.prepare(
            "UPDATE node_commands SET status = 'sent' WHERE node_id = ?1 AND status = 'queued' RETURNING id, action, target",
        )?;
        let rows = statement.query_map([node_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    })
}

pub fn finish_command(db: &Db, node_id: &str, id: &str, ok: bool, result: &Value) -> Result<()> {
    let changed = db.lock().execute(
        "UPDATE node_commands SET status = ?3, result = ?4, finished_at = ?5
         WHERE id = ?1 AND node_id = ?2 AND status = 'sent'",
        params![id, node_id, if ok { "succeeded" } else { "failed" }, result.to_string(), now()],
    )?;
    expect_change(changed, "command")
}

pub fn commands(db: &Db, node_id: &str, limit: usize) -> Result<Vec<NodeCommand>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(
        "SELECT id, node_id, action, status, result, created_by, created_at, finished_at, target
         FROM node_commands WHERE node_id = ?1 ORDER BY created_at DESC LIMIT ?2",
    )?;
    let rows = statement
        .query_map(params![node_id, limit as i64], |r| {
            Ok(NodeCommand {
                id: r.get(0)?,
                node_id: r.get(1)?,
                action: r.get(2)?,
                status: r.get(3)?,
                result: json(r.get(4)?),
                created_by: r.get(5)?,
                created_at: r.get(6)?,
                finished_at: r.get(7)?,
                target: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_work_once_and_commands_are_handed_out_once() {
        let db = Db::in_memory().unwrap();
        let token = create_token(&db, "ana", 5).unwrap();
        let caps = Value::Array(vec![]);
        let enrollment =
            Enrollment { name: "vps", os: "linux", agent_version: "0", public_key: "k", capabilities: &caps };
        let node = enroll(&db, &token, &enrollment).unwrap();
        assert!(node.online);
        assert!(enroll(&db, &token, &enrollment).is_err());
        let expired = create_token(&db, "ana", -1).unwrap();
        assert!(enroll(&db, &expired, &enrollment).is_err());

        let command = queue_command(&db, &node.id, "ping", None, "ana").unwrap();
        assert_eq!(take_commands(&db, &node.id).unwrap().len(), 1);
        assert!(take_commands(&db, &node.id).unwrap().is_empty());
        finish_command(&db, &node.id, &command.id, true, &Value::Null).unwrap();
        assert!(finish_command(&db, &node.id, &command.id, true, &Value::Null).is_err());
    }
}
