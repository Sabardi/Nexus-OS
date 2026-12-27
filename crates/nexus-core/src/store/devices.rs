//! Saved device settings. Their content belongs to the lab, not to the store.

use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;
use serde_json::Value;

use super::{clean_name, expect_change};
use crate::{db::Db, new_id, now, Error, Result};

#[derive(Debug, Clone, Serialize)]
pub struct DeviceProfile {
    pub id: String,
    pub name: String,
    pub config: Value,
    pub created_at: String,
}

fn read(row: &Row) -> rusqlite::Result<DeviceProfile> {
    let config: String = row.get(2)?;
    Ok(DeviceProfile {
        id: row.get(0)?,
        name: row.get(1)?,
        config: serde_json::from_str(&config).unwrap_or_default(),
        created_at: row.get(3)?,
    })
}

pub fn list(db: &Db) -> Result<Vec<DeviceProfile>> {
    let connection = db.lock();
    let mut statement =
        connection.prepare_cached("SELECT id, name, config, created_at FROM device_profiles ORDER BY name")?;
    let rows = statement.query_map([], read)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(db: &Db, id: &str) -> Result<DeviceProfile> {
    db.lock()
        .query_row("SELECT id, name, config, created_at FROM device_profiles WHERE id = ?1", [id], read)
        .optional()?
        .ok_or_else(|| Error::not_found("device"))
}

/// Create a device, or change the one with the given id.
pub fn save(db: &Db, id: Option<&str>, name: &str, config: &Value) -> Result<DeviceProfile> {
    let name = clean_name("the device name", name)?;
    let id = match id {
        Some(id) => {
            let changed = db.lock().execute(
                "UPDATE device_profiles SET name = ?2, config = ?3 WHERE id = ?1",
                params![id, name, config.to_string()],
            )?;
            expect_change(changed, "device")?;
            id.to_owned()
        }
        None => {
            let id = new_id();
            db.lock().execute(
                "INSERT INTO device_profiles (id, name, config, created_at) VALUES (?1, ?2, ?3, ?4)",
                params![id, name, config.to_string(), now()],
            )?;
            id
        }
    };
    get(db, &id)
}

pub fn delete(db: &Db, id: &str) -> Result<()> {
    let changed = db.lock().execute("DELETE FROM device_profiles WHERE id = ?1", [id])?;
    expect_change(changed, "device")
}
