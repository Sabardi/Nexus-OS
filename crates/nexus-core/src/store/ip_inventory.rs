use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{clean_name, clean_text, expect_change};
use crate::{db::Db, new_id, now, Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Allocation {
    Active,
    Pending,
    Released,
}

impl Allocation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Pending => "pending",
            Self::Released => "released",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct IpRecord {
    pub id: String,
    pub address: String,
    pub ip_type: &'static str,
    pub provider: String,
    pub server: String,
    pub interface: String,
    pub allocation_status: String,
    pub notes: String,
    pub egress_ip: Option<String>,
    pub health: String,
    pub health_detail: String,
    pub last_checked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IpInput {
    pub address: String,
    pub provider: String,
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub interface: String,
    pub allocation_status: Allocation,
    #[serde(default)]
    pub notes: String,
}

impl IpInput {
    pub fn validate(&mut self) -> Result<()> {
        let address: std::net::IpAddr =
            self.address.trim().parse().map_err(|_| Error::invalid("enter a valid IPv4 or IPv6 address"))?;
        if address.is_unspecified() || address.is_multicast() {
            return Err(Error::invalid("this address cannot be used by a proxy"));
        }
        self.address = address.to_string();
        self.provider = clean_name("the provider", &self.provider)?;
        self.server = clean_text("the server", &self.server, 80)?;
        self.interface = clean_text("the interface", &self.interface, 80)?;
        self.notes = clean_text("the notes", &self.notes, 500)?;
        Ok(())
    }
}

const COLUMNS: &str = "id, address, provider, server, interface, allocation_status, notes, egress_ip,
    health, health_detail, last_checked_at, created_at";

fn read(row: &Row) -> rusqlite::Result<IpRecord> {
    let address: String = row.get(1)?;
    Ok(IpRecord {
        id: row.get(0)?,
        ip_type: if address.contains(':') { "ipv6" } else { "ipv4" },
        address,
        provider: row.get(2)?,
        server: row.get(3)?,
        interface: row.get(4)?,
        allocation_status: row.get(5)?,
        notes: row.get(6)?,
        egress_ip: row.get(7)?,
        health: row.get(8)?,
        health_detail: row.get(9)?,
        last_checked_at: row.get(10)?,
        created_at: row.get(11)?,
    })
}

pub fn list(db: &Db) -> Result<Vec<IpRecord>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(&format!("SELECT {COLUMNS} FROM ip_inventory ORDER BY address"))?;
    let rows = statement.query_map([], read)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(db: &Db, id: &str) -> Result<IpRecord> {
    db.lock()
        .query_row(&format!("SELECT {COLUMNS} FROM ip_inventory WHERE id = ?1"), [id], read)
        .optional()?
        .ok_or_else(|| Error::not_found("IP address"))
}

pub fn save(db: &Db, id: Option<&str>, input: &IpInput) -> Result<IpRecord> {
    let new = id.map_or_else(new_id, str::to_owned);
    let changed = db.lock().execute(
        if id.is_none() {
            "INSERT INTO ip_inventory (id, address, provider, server, interface, allocation_status, notes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"
        } else {
            "UPDATE ip_inventory SET address = ?2, provider = ?3, server = ?4, interface = ?5,
               allocation_status = ?6, notes = ?7, health = 'unchecked', health_detail = '', egress_ip = NULL
             WHERE id = ?1 AND ?8 IS NOT NULL"
        },
        params![
            new,
            input.address,
            input.provider,
            input.server,
            input.interface,
            input.allocation_status.as_str(),
            input.notes,
            now()
        ],
    )?;
    expect_change(changed, "IP address")?;
    get(db, &new)
}

pub fn save_health(db: &Db, id: &str, health: &str, detail: &str, egress_ip: Option<&str>) -> Result<IpRecord> {
    let changed = db.lock().execute(
        "UPDATE ip_inventory SET health = ?2, health_detail = ?3, egress_ip = ?4, last_checked_at = ?5 WHERE id = ?1",
        params![id, health, detail, egress_ip, now()],
    )?;
    expect_change(changed, "IP address")?;
    get(db, id)
}

pub fn delete(db: &Db, id: &str) -> Result<()> {
    let changed = db.lock().execute("DELETE FROM ip_inventory WHERE id = ?1", [id])?;
    expect_change(changed, "IP address")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalises_and_rejects_addresses() {
        let input = |address: &str| IpInput {
            address: address.into(),
            provider: "VPS".into(),
            server: String::new(),
            interface: String::new(),
            allocation_status: Allocation::Active,
            notes: String::new(),
        };
        let db = Db::in_memory().unwrap();
        let mut v6 = input("2001:DB8::0001");
        v6.validate().unwrap();
        let record = save(&db, None, &v6).unwrap();
        assert_eq!((record.address.as_str(), record.ip_type), ("2001:db8::1", "ipv6"));
        assert!(input("0.0.0.0").validate().is_err());
        assert!(input("300.1.1.1").validate().is_err());
    }
}
