use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{clean_name, clean_text, expect_change};
use crate::{db::Db, new_id, now, Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserChoice {
    Auto,
    Chrome,
    Chromium,
    Edge,
    Brave,
    Firefox,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebRtcPolicy {
    /// UDP may only be used through the proxy, so the real address is not exposed.
    ProxyOnly,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileSettings {
    pub browser: BrowserChoice,
    pub start_url: String,
    /// BCP 47 tag such as `id-ID`. Empty keeps the browser default.
    pub language: String,
    /// IANA zone such as `Asia/Makassar`. Empty keeps the system zone.
    pub timezone: String,
    pub user_agent: String,
    pub window_width: u32,
    pub window_height: u32,
    pub webrtc: WebRtcPolicy,
}

impl Default for ProfileSettings {
    fn default() -> Self {
        Self {
            browser: BrowserChoice::Auto,
            start_url: String::new(),
            language: String::new(),
            timezone: String::new(),
            user_agent: String::new(),
            window_width: 1280,
            window_height: 800,
            webrtc: WebRtcPolicy::ProxyOnly,
        }
    }
}

impl ProfileSettings {
    pub fn validate(&mut self) -> Result<()> {
        for text in [&mut self.start_url, &mut self.language, &mut self.timezone, &mut self.user_agent] {
            *text = text.trim().to_owned();
        }
        if !self.start_url.is_empty()
            && !["https://", "http://"].iter().any(|scheme| self.start_url.starts_with(scheme))
        {
            return Err(Error::invalid("the start page must begin with https:// or http://"));
        }
        let tag_ok = self.language.len() <= 35 && self.language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !tag_ok {
            return Err(Error::invalid("the language must look like id-ID or en-US"));
        }
        let zone_ok = self.timezone.len() <= 64
            && !self.timezone.starts_with('/')
            && self.timezone.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c));
        if !zone_ok {
            return Err(Error::invalid("the time zone must look like Asia/Makassar"));
        }
        if self.user_agent.len() > 512 || self.user_agent.chars().any(char::is_control) {
            return Err(Error::invalid("the user agent is too long or has control characters"));
        }
        if !(400..=7680).contains(&self.window_width) || !(300..=4320).contains(&self.window_height) {
            return Err(Error::invalid("the window size is out of range"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Profile {
    pub id: String,
    pub environment_id: String,
    pub name: String,
    /// Overrides the proxy of the environment.
    pub proxy_id: Option<String>,
    pub settings: ProfileSettings,
    pub notes: String,
    pub tags: Vec<String>,
    /// Device settings for tests. They do not apply to normal starts.
    pub device_id: Option<String>,
    pub created_at: String,
    pub last_used_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileInput {
    pub environment_id: String,
    pub name: String,
    #[serde(default)]
    pub proxy_id: Option<String>,
    #[serde(default)]
    pub settings: ProfileSettings,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub device_id: Option<String>,
}

impl ProfileInput {
    pub fn validate(&mut self) -> Result<()> {
        self.name = clean_name("the profile name", &self.name)?;
        self.notes = clean_text("the notes", &self.notes, 2000)?;
        let mut tags: Vec<String> = Vec::new();
        for tag in &self.tags {
            let tag = tag.trim();
            if tag.chars().count() > 30 || tag.contains(',') || tag.chars().any(char::is_control) {
                return Err(Error::invalid("a label must have at most 30 characters and no comma"));
            }
            if !tag.is_empty() && !tags.iter().any(|known| known.eq_ignore_ascii_case(tag)) {
                tags.push(tag.to_owned());
            }
        }
        if tags.len() > 10 {
            return Err(Error::invalid("a profile can have at most 10 labels"));
        }
        self.tags = tags;
        for id in [&mut self.proxy_id, &mut self.device_id] {
            if id.as_deref() == Some("") {
                *id = None;
            }
        }
        self.settings.validate()
    }
}

const COLUMNS: &str = "id, environment_id, name, proxy_id, settings, notes, created_at, last_used_at, tags, device_id";

fn read(row: &Row) -> rusqlite::Result<Profile> {
    let settings: String = row.get(4)?;
    Ok(Profile {
        id: row.get(0)?,
        environment_id: row.get(1)?,
        name: row.get(2)?,
        proxy_id: row.get(3)?,
        settings: serde_json::from_str(&settings)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e)))?,
        notes: row.get(5)?,
        created_at: row.get(6)?,
        last_used_at: row.get(7)?,
        tags: serde_json::from_str(&row.get::<_, String>(8)?).unwrap_or_default(),
        device_id: row.get(9)?,
    })
}

pub fn list(db: &Db, environment_id: Option<&str>) -> Result<Vec<Profile>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM browser_profiles WHERE ?1 IS NULL OR environment_id = ?1 ORDER BY name"
    ))?;
    let rows = statement.query_map([environment_id], read)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(db: &Db, id: &str) -> Result<Profile> {
    db.lock()
        .query_row(&format!("SELECT {COLUMNS} FROM browser_profiles WHERE id = ?1"), [id], read)
        .optional()?
        .ok_or_else(|| Error::not_found("profile"))
}

pub fn create(db: &Db, input: &ProfileInput) -> Result<Profile> {
    let id = new_id();
    db.lock().execute(
        "INSERT INTO browser_profiles (id, environment_id, name, proxy_id, settings, notes, created_at, tags, device_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            id,
            input.environment_id,
            input.name,
            input.proxy_id,
            serde_json::to_string(&input.settings)?,
            input.notes,
            now(),
            serde_json::to_string(&input.tags)?,
            input.device_id
        ],
    )?;
    get(db, &id)
}

pub fn update(db: &Db, id: &str, input: &ProfileInput) -> Result<Profile> {
    let changed = db.lock().execute(
        "UPDATE browser_profiles SET environment_id = ?2, name = ?3, proxy_id = ?4, settings = ?5, notes = ?6,
             tags = ?7, device_id = ?8
         WHERE id = ?1",
        params![
            id,
            input.environment_id,
            input.name,
            input.proxy_id,
            serde_json::to_string(&input.settings)?,
            input.notes,
            serde_json::to_string(&input.tags)?,
            input.device_id
        ],
    )?;
    expect_change(changed, "profile")?;
    get(db, id)
}

/// Record a launch on the profile and its environment.
pub fn touch(db: &Db, id: &str) -> Result<()> {
    let at = now();
    db.transaction(|tx| {
        tx.execute("UPDATE browser_profiles SET last_used_at = ?2 WHERE id = ?1", [id, &at])?;
        tx.execute(
            "UPDATE environments SET last_used_at = ?2
             WHERE id = (SELECT environment_id FROM browser_profiles WHERE id = ?1)",
            [id, &at],
        )?;
        Ok(())
    })
}

pub fn delete(db: &Db, id: &str) -> Result<()> {
    let changed = db.lock().execute("DELETE FROM browser_profiles WHERE id = ?1", [id])?;
    expect_change(changed, "profile")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_cleaned() {
        let input = |tags: &[&str]| ProfileInput {
            environment_id: "e".into(),
            name: "p".into(),
            proxy_id: None,
            settings: ProfileSettings::default(),
            notes: String::new(),
            tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
            device_id: None,
        };
        let mut good = input(&[" Shop ", "shop", "", "id"]);
        good.validate().unwrap();
        assert_eq!(good.tags, ["Shop", "id"]);
        assert!(input(&["a,b"]).validate().is_err());
        assert!(input(&["a".repeat(31).as_str()]).validate().is_err());
    }

    #[test]
    fn settings_are_validated() {
        let check = |json: serde_json::Value| {
            serde_json::from_value::<ProfileSettings>(json).map_err(Error::from).and_then(|mut s| s.validate())
        };
        check(serde_json::json!({"language": "id-ID", "timezone": "Asia/Makassar"})).unwrap();
        for bad in [
            serde_json::json!({"start_url": "file:///etc/passwd"}),
            serde_json::json!({"language": "id --no-sandbox"}),
            serde_json::json!({"timezone": "/etc/localtime"}),
            serde_json::json!({"user_agent": "a\nb"}),
            serde_json::json!({"window_width": 1}),
            serde_json::json!({"unknown": 1}),
        ] {
            assert!(check(bad.clone()).is_err(), "{bad}");
        }
    }
}
