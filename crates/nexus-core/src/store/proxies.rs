//! Proxies the user runs here (`local`) or owns elsewhere (`remote`).

use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{clean_name, clean_text, expect_change};
use crate::{db::Db, new_id, now, Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyKind {
    Local,
    Remote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    Http,
    Socks5,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Proxy {
    pub id: String,
    pub name: String,
    pub kind: ProxyKind,
    pub engine: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    #[serde(skip)]
    pub secret_id: Option<String>,
    pub egress_ip: Option<String>,
    pub max_connections: u32,
    pub connect_timeout_s: u32,
    pub idle_timeout_s: u32,
    pub allow_private_destinations: bool,
    pub autostart: bool,
    pub provider: String,
    pub last_check: Option<serde_json::Value>,
    pub created_at: String,
    /// Set when the connection is encrypted between two NEXUS programs.
    pub tls_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProxyInput {
    pub name: String,
    pub kind: ProxyKind,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub egress_ip: String,
    #[serde(default = "default_connections")]
    pub max_connections: u32,
    #[serde(default = "default_connect_timeout")]
    pub connect_timeout_s: u32,
    #[serde(default = "default_idle_timeout")]
    pub idle_timeout_s: u32,
    #[serde(default)]
    pub allow_private_destinations: bool,
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub provider: String,
    /// Remote proxies: the user states that they own this server.
    #[serde(default)]
    pub ownership_confirmed: bool,
    /// Only set by NEXUS itself. An update without it keeps the stored value.
    #[serde(skip)]
    pub tls_fingerprint: Option<String>,
}

fn default_connections() -> u32 {
    256
}
fn default_connect_timeout() -> u32 {
    15
}
fn default_idle_timeout() -> u32 {
    300
}

/// A host name or IP address, without scheme, port or path.
pub fn valid_host(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c))
}

impl ProxyInput {
    /// A proxy with default limits and without a password.
    pub fn new(name: &str, kind: ProxyKind, protocol: Protocol, host: &str, port: u16) -> Self {
        Self {
            name: name.into(),
            kind,
            protocol,
            host: host.into(),
            port,
            username: String::new(),
            egress_ip: String::new(),
            max_connections: default_connections(),
            connect_timeout_s: default_connect_timeout(),
            idle_timeout_s: default_idle_timeout(),
            allow_private_destinations: false,
            autostart: false,
            provider: String::new(),
            ownership_confirmed: false,
            tls_fingerprint: None,
        }
    }

    /// `protected_ports` are the ports reserved for management access.
    pub fn validate(&mut self, protected_ports: &[u16], has_password: bool) -> Result<()> {
        self.name = clean_name("the proxy name", &self.name)?;
        self.provider = clean_text("the provider", &self.provider, 120)?;
        self.host = self.host.trim().to_owned();
        self.username = self.username.trim().to_owned();
        self.egress_ip = self.egress_ip.trim().to_owned();
        if self.port == 0 {
            return Err(Error::invalid("the port must be 1 to 65535"));
        }
        if self.username.len() > 255 || self.username.contains(':') {
            return Err(Error::invalid("the proxy username is too long or contains a colon"));
        }
        if self.username.is_empty() == has_password {
            return Err(Error::invalid("set both a username and a password, or neither"));
        }
        if !(1..=10_000).contains(&self.max_connections)
            || !(1..=300).contains(&self.connect_timeout_s)
            || !(5..=86_400).contains(&self.idle_timeout_s)
        {
            return Err(Error::invalid("a connection limit or timeout is out of range"));
        }
        if !self.egress_ip.is_empty() && self.egress_ip.parse::<std::net::IpAddr>().is_err() {
            return Err(Error::invalid("the egress address must be an IP address"));
        }
        match self.kind {
            ProxyKind::Local => {
                let host: std::net::IpAddr =
                    self.host.parse().map_err(|_| Error::invalid("the listen address must be an IP address"))?;
                if protected_ports.contains(&self.port) {
                    return Err(Error::invalid(format!(
                        "port {} is reserved for management access such as RDP or SSH",
                        self.port
                    )));
                }
                if !host.is_loopback() && !has_password {
                    return Err(Error::invalid(
                        "a proxy that other computers can reach must have a username and password",
                    ));
                }
            }
            ProxyKind::Remote => {
                if !valid_host(&self.host) {
                    return Err(Error::invalid("the host must be a host name or IP address"));
                }
                if !self.ownership_confirmed || self.provider.is_empty() {
                    return Err(Error::invalid(
                        "confirm that this server is yours and name its provider; public or shared proxies are not supported",
                    ));
                }
            }
        }
        Ok(())
    }
}

const COLUMNS: &str = "id, name, kind, engine, protocol, host, port, username, secret_id, egress_ip,
    max_connections, connect_timeout_s, idle_timeout_s, allow_private_destinations, autostart,
    provider, last_check, created_at, tls_fingerprint";

fn read(row: &Row) -> rusqlite::Result<Proxy> {
    let (kind, protocol): (String, String) = (row.get(2)?, row.get(4)?);
    let last_check: Option<String> = row.get(16)?;
    Ok(Proxy {
        id: row.get(0)?,
        name: row.get(1)?,
        kind: if kind == "local" { ProxyKind::Local } else { ProxyKind::Remote },
        engine: row.get(3)?,
        protocol: if protocol == "http" { Protocol::Http } else { Protocol::Socks5 },
        host: row.get(5)?,
        port: row.get(6)?,
        username: row.get(7)?,
        secret_id: row.get(8)?,
        egress_ip: row.get(9)?,
        max_connections: row.get(10)?,
        connect_timeout_s: row.get(11)?,
        idle_timeout_s: row.get(12)?,
        allow_private_destinations: row.get(13)?,
        autostart: row.get(14)?,
        provider: row.get(15)?,
        last_check: last_check.and_then(|text| serde_json::from_str(&text).ok()),
        created_at: row.get(17)?,
        tls_fingerprint: row.get(18)?,
    })
}

pub fn list(db: &Db) -> Result<Vec<Proxy>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(&format!("SELECT {COLUMNS} FROM proxies ORDER BY name"))?;
    let rows = statement.query_map([], read)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(db: &Db, id: &str) -> Result<Proxy> {
    db.lock()
        .query_row(&format!("SELECT {COLUMNS} FROM proxies WHERE id = ?1"), [id], read)
        .optional()?
        .ok_or_else(|| Error::not_found("proxy"))
}

/// Insert (`id` is `None`) or replace a validated proxy.
pub fn save(db: &Db, id: Option<&str>, input: &ProxyInput, secret_id: Option<&str>) -> Result<Proxy> {
    let empty_as_null = |value: &str| (!value.is_empty()).then(|| value.to_owned());
    let kind = if input.kind == ProxyKind::Local { "local" } else { "remote" };
    let new = id.map_or_else(new_id, str::to_owned);
    let changed = db.lock().execute(
        if id.is_none() {
            "INSERT INTO proxies (id, name, kind, protocol, host, port, username, secret_id, egress_ip,
               max_connections, connect_timeout_s, idle_timeout_s, allow_private_destinations, autostart, provider, created_at,
               tls_fingerprint)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)"
        } else {
            "UPDATE proxies SET name = ?2, kind = ?3, protocol = ?4, host = ?5, port = ?6, username = ?7, secret_id = ?8,
               egress_ip = ?9, max_connections = ?10, connect_timeout_s = ?11, idle_timeout_s = ?12,
               allow_private_destinations = ?13, autostart = ?14, provider = ?15, last_check = NULL,
               tls_fingerprint = coalesce(?17, tls_fingerprint)
             WHERE id = ?1 AND ?16 IS NOT NULL"
        },
        params![
            new,
            input.name,
            kind,
            input.protocol.as_str(),
            input.host,
            input.port,
            empty_as_null(&input.username),
            secret_id,
            empty_as_null(&input.egress_ip),
            input.max_connections,
            input.connect_timeout_s,
            input.idle_timeout_s,
            input.allow_private_destinations,
            input.autostart,
            input.provider,
            now(),
            input.tls_fingerprint
        ],
    )?;
    expect_change(changed, "proxy")?;
    get(db, &new)
}

pub fn save_check(db: &Db, id: &str, check: &impl Serialize) -> Result<()> {
    db.lock().execute("UPDATE proxies SET last_check = ?2 WHERE id = ?1", [id, &serde_json::to_string(check)?])?;
    Ok(())
}

pub fn delete(db: &Db, id: &str) -> Result<()> {
    let changed = db.lock().execute("DELETE FROM proxies WHERE id = ?1", [id])?;
    expect_change(changed, "proxy")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(kind: ProxyKind, host: &str, port: u16) -> ProxyInput {
        serde_json::from_value(serde_json::json!({
            "name": "a", "kind": kind, "protocol": "http", "host": host, "port": port
        }))
        .unwrap()
    }

    #[test]
    fn protects_management_ports_and_open_listeners() {
        assert!(input(ProxyKind::Local, "127.0.0.1", 3389).validate(&[3389], false).is_err());
        assert!(input(ProxyKind::Local, "0.0.0.0", 8080).validate(&[], false).is_err());
        let mut open = input(ProxyKind::Local, "0.0.0.0", 8080);
        open.username = "u".into();
        open.validate(&[3389], true).unwrap();
        input(ProxyKind::Local, "127.0.0.1", 8080).validate(&[3389], false).unwrap();
    }

    #[test]
    fn remote_proxy_needs_confirmed_ownership() {
        let mut remote = input(ProxyKind::Remote, "vps.example.net", 1080);
        assert!(remote.validate(&[], false).is_err());
        remote.provider = "My VPS".into();
        remote.ownership_confirmed = true;
        remote.validate(&[], false).unwrap();
        remote.host = "bad host/".into();
        assert!(remote.validate(&[], false).is_err());
    }

    #[test]
    fn local_ports_are_unique() {
        let db = Db::in_memory().unwrap();
        save(&db, None, &input(ProxyKind::Local, "127.0.0.1", 8080), None).unwrap();
        let mut second = input(ProxyKind::Local, "127.0.0.1", 8080);
        second.name = "b".into();
        assert_eq!(save(&db, None, &second, None).unwrap_err().kind, crate::ErrorKind::Conflict);
    }
}
