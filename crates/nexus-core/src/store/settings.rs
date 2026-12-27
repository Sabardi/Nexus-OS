use rusqlite::OptionalExtension;
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::{db::Db, Error, Result};

/// Settings that can be changed from the dashboard.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppSettings {
    /// Service that answers a GET request with the caller's IP address as text.
    pub egress_echo_url: String,
    /// Browser executable to use instead of the detected one.
    pub browser_path: String,
    /// Finished automation runs older than this are removed.
    pub run_retention_days: u32,
    /// Like `egress_echo_url`, but reachable over IPv6.
    pub egress_echo_url_v6: String,
    /// Optional server for the WebRTC test, such as `stun:stun.example.com:3478`.
    pub stun_url: String,
    /// Optional MMDB files on this computer for location and network owner.
    pub geoip_city_db: String,
    pub geoip_asn_db: String,
    pub keep_network_history: bool,
    /// Browser and network inspections older than this are removed.
    pub inspection_retention_days: u32,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            egress_echo_url: "https://api.ipify.org".into(),
            browser_path: String::new(),
            run_retention_days: 30,
            egress_echo_url_v6: "https://api6.ipify.org".into(),
            stun_url: String::new(),
            geoip_city_db: String::new(),
            geoip_asn_db: String::new(),
            keep_network_history: true,
            inspection_retention_days: 90,
        }
    }
}

impl AppSettings {
    pub fn validate(&self) -> Result<()> {
        let is_web = |url: &str| url.starts_with("https://") || url.starts_with("http://");
        if !is_web(&self.egress_echo_url) || !is_web(&self.egress_echo_url_v6) {
            return Err(Error::invalid("the egress check address must start with https:// or http://"));
        }
        if !self.browser_path.is_empty() && !std::path::Path::new(&self.browser_path).is_file() {
            return Err(Error::invalid("the browser path is not a file on this computer"));
        }
        if !self.stun_url.is_empty() && !self.stun_url.starts_with("stun:") {
            return Err(Error::invalid("the STUN server must look like stun:stun.example.com:3478"));
        }
        for path in [&self.geoip_city_db, &self.geoip_asn_db] {
            if !path.is_empty() && !std::path::Path::new(path).is_file() {
                return Err(Error::invalid("the IP database is not a file on this computer"));
            }
        }
        if [self.run_retention_days, self.inspection_retention_days].iter().any(|days| !(1..=3650).contains(days)) {
            return Err(Error::invalid("retention must be 1 to 3650 days"));
        }
        Ok(())
    }
}

pub fn load(db: &Db) -> Result<AppSettings> {
    Ok(get(db, "app")?.unwrap_or_default())
}

pub fn save(db: &Db, settings: &AppSettings) -> Result<()> {
    settings.validate()?;
    set(db, "app", settings)
}

pub fn get<T: DeserializeOwned>(db: &Db, key: &str) -> Result<Option<T>> {
    let text: Option<String> =
        db.lock().query_row("SELECT value FROM system_settings WHERE key = ?1", [key], |r| r.get(0)).optional()?;
    text.map(|t| serde_json::from_str(&t).map_err(Error::from)).transpose()
}

pub fn set<T: Serialize>(db: &Db, key: &str, value: &T) -> Result<()> {
    db.lock().execute(
        "INSERT INTO system_settings (key, value) VALUES (?1, ?2)
         ON CONFLICT (key) DO UPDATE SET value = ?2",
        [key, &serde_json::to_string(value)?],
    )?;
    Ok(())
}
