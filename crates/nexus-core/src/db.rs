//! SQLite access and migrations.

use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use rusqlite::{Connection, Transaction};

use crate::{Error, Result};

const MIGRATIONS: &[&str] = &[
    include_str!("../migrations/0001_initial.sql"),
    include_str!("../migrations/0002_version_0_2.sql"),
    include_str!("../migrations/0003_lab.sql"),
];

#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

/// What to do when an existing database is older than this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationPolicy {
    /// Stop and tell the user. New databases are still created.
    RequireApproval,
    Approved,
}

impl Db {
    pub fn open(path: &Path, policy: MigrationPolicy) -> Result<Self> {
        let connection = Connection::open(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        let db = Self::prepare(connection)?;
        db.migrate(policy, Some(path))?;
        Ok(db)
    }

    pub fn in_memory() -> Result<Self> {
        let db = Self::prepare(Connection::open_in_memory()?)?;
        db.migrate(MigrationPolicy::Approved, None)?;
        Ok(db)
    }

    fn prepare(connection: Connection) -> Result<Self> {
        connection.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;",
        )?;
        Ok(Self(Arc::new(Mutex::new(connection))))
    }

    /// A panic while holding the lock rolls its transaction back, so the
    /// connection itself stays usable.
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn transaction<T>(&self, work: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut connection = self.lock();
        let tx = connection.transaction()?;
        let value = work(&tx)?;
        tx.commit()?;
        Ok(value)
    }

    pub fn schema_version(&self) -> Result<usize> {
        Ok(self.lock().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize)
    }

    fn migrate(&self, policy: MigrationPolicy, path: Option<&Path>) -> Result<()> {
        let current = self.schema_version()?;
        if current > MIGRATIONS.len() {
            return Err(Error::invalid("this database was created by a newer NEXUS version"));
        }
        if current == MIGRATIONS.len() {
            return Ok(());
        }
        if current > 0 {
            if policy == MigrationPolicy::RequireApproval {
                return Err(Error::new(
                    crate::ErrorKind::ApprovalRequired,
                    format!(
                        "the database needs {} migration(s); review the changelog, then run `nexus migrate --approve`",
                        MIGRATIONS.len() - current
                    ),
                ));
            }
            if let Some(path) = path {
                self.backup_to(&path.with_extension(format!("before-v{}.db", MIGRATIONS.len())))?;
            }
        }
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            self.transaction(|tx| {
                tx.execute_batch(sql)?;
                tx.pragma_update(None, "user_version", (index + 1) as i64)?;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Write a consistent copy of the live database to a new file.
    pub fn backup_to(&self, target: &Path) -> Result<()> {
        let target = target.to_str().ok_or_else(|| Error::invalid("backup path is not UTF-8"))?;
        self.lock().execute("VACUUM INTO ?1", [target])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_reopens_and_backs_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nexus.db");
        let db = Db::open(&path, MigrationPolicy::RequireApproval).unwrap();
        assert_eq!(db.schema_version().unwrap(), MIGRATIONS.len());
        db.lock().execute("INSERT INTO system_settings VALUES ('a', 'b')", []).unwrap();
        let copy = dir.path().join("copy.db");
        db.backup_to(&copy).unwrap();
        drop(db);
        let copy = Db::open(&copy, MigrationPolicy::RequireApproval).unwrap();
        let value: String =
            copy.lock().query_row("SELECT value FROM system_settings WHERE key = 'a'", [], |r| r.get(0)).unwrap();
        assert_eq!(value, "b");
    }

    #[test]
    fn refuses_a_newer_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nexus.db");
        let db = Db::open(&path, MigrationPolicy::Approved).unwrap();
        db.lock().pragma_update(None, "user_version", 999).unwrap();
        drop(db);
        assert!(Db::open(&path, MigrationPolicy::Approved).is_err());
    }

    #[test]
    fn foreign_keys_are_enforced() {
        let db = Db::in_memory().unwrap();
        let error = db
            .lock()
            .execute("INSERT INTO sessions VALUES ('h', 'missing', 'a', 'b')", [])
            .map_err(Error::from)
            .unwrap_err();
        assert_eq!(error.kind, crate::ErrorKind::Conflict);
    }
}
