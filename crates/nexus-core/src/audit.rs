//! Append-only, hash-chained audit log.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{db::Db, now, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Denied,
    Failure,
}

impl Outcome {
    fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Denied => "denied",
            Self::Failure => "failure",
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AuditEntry {
    pub seq: i64,
    pub at: String,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub outcome: String,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct ChainStatus {
    pub entries: usize,
    /// Sequence number of the first entry that does not match its hash.
    pub broken_at: Option<i64>,
}

fn chain_hash(prev: &str, fields: [&str; 6]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(prev);
    for field in fields {
        hasher.update((field.len() as u64).to_le_bytes());
        hasher.update(field);
    }
    hex::encode(hasher.finalize())
}

pub fn record(db: &Db, actor: &str, action: &str, target: &str, outcome: Outcome, detail: &str) -> Result<()> {
    let at = now();
    db.transaction(|tx| {
        let prev: String = tx
            .query_row("SELECT hash FROM audit_logs ORDER BY seq DESC LIMIT 1", [], |r| r.get(0))
            .optional()?
            .unwrap_or_default();
        let hash = chain_hash(&prev, [&at, actor, action, target, outcome.as_str(), detail]);
        tx.execute(
            "INSERT INTO audit_logs (at, actor, action, target, outcome, detail, prev_hash, hash)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![at, actor, action, target, outcome.as_str(), detail, prev, hash],
        )?;
        Ok(())
    })
}

/// Newest entries first; `before` continues from an earlier page.
pub fn list(db: &Db, search: &str, before: Option<i64>, limit: usize) -> Result<Vec<AuditEntry>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(
        "SELECT seq, at, actor, action, target, outcome, detail FROM audit_logs
         WHERE seq < ?1 AND (?2 = '' OR instr(lower(actor || ' ' || action || ' ' || target || ' ' || detail), lower(?2)) > 0)
         ORDER BY seq DESC LIMIT ?3",
    )?;
    let rows = statement.query_map(params![before.unwrap_or(i64::MAX), search, limit.min(1000) as i64], |r| {
        Ok(AuditEntry {
            seq: r.get(0)?,
            at: r.get(1)?,
            actor: r.get(2)?,
            action: r.get(3)?,
            target: r.get(4)?,
            outcome: r.get(5)?,
            detail: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn verify(db: &Db) -> Result<ChainStatus> {
    let connection = db.lock();
    let mut statement = connection.prepare(
        "SELECT seq, at, actor, action, target, outcome, detail, prev_hash, hash FROM audit_logs ORDER BY seq",
    )?;
    let mut rows = statement.query([])?;
    let (mut prev, mut entries) = (String::new(), 0);
    while let Some(row) = rows.next()? {
        entries += 1;
        let mut text = [const { String::new() }; 8];
        for (index, slot) in text.iter_mut().enumerate() {
            *slot = row.get(index + 1)?;
        }
        let [at, actor, action, target, outcome, detail, stored_prev, stored] = &text;
        if *stored_prev != prev || *stored != chain_hash(&prev, [at, actor, action, target, outcome, detail]) {
            return Ok(ChainStatus { entries, broken_at: Some(row.get(0)?) });
        }
        prev.clone_from(stored);
    }
    Ok(ChainStatus { entries, broken_at: None })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_detects_tampering_and_blocks_edits() {
        let db = Db::in_memory().unwrap();
        for n in 0..3 {
            record(&db, "ana", "test.action", &format!("t{n}"), Outcome::Success, "").unwrap();
        }
        assert_eq!(verify(&db).unwrap().broken_at, None);
        assert!(db.lock().execute("UPDATE audit_logs SET actor = 'eve'", []).is_err());
        assert!(db.lock().execute("DELETE FROM audit_logs", []).is_err());
        db.lock()
            .execute_batch("DROP TRIGGER audit_logs_no_update; UPDATE audit_logs SET actor = 'eve' WHERE seq = 2;")
            .unwrap();
        assert_eq!(verify(&db).unwrap().broken_at, Some(2));
    }

    #[test]
    fn list_filters_and_pages() {
        let db = Db::in_memory().unwrap();
        for n in 0..5 {
            record(&db, "ana", "proxy.start", &format!("p{n}"), Outcome::Success, "").unwrap();
        }
        let page = list(&db, "PROXY", None, 2).unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(list(&db, "", Some(page[1].seq), 10).unwrap().len(), 3);
        assert!(list(&db, "nothing", None, 10).unwrap().is_empty());
    }
}
