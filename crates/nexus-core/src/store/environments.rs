use rusqlite::{params, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::{clean_name, clean_text, expect_change};
use crate::{db::Db, new_id, now, Error, Result};

/// What happens to an environment's traffic when its proxy is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutePolicy {
    /// The proxy must answer before a browser starts; later failures block traffic.
    ProxyRequired,
    /// The browser may start, but traffic is blocked while the proxy is down.
    FailClosed,
    /// No proxy. The computer's own connection is used, by explicit choice.
    ManualDirect,
    /// Like `ProxyRequired`, with one user-approved replacement proxy.
    ApprovedFailover,
}

impl RoutePolicy {
    const ALL: [Self; 4] = [Self::ProxyRequired, Self::FailClosed, Self::ManualDirect, Self::ApprovedFailover];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ProxyRequired => "proxy_required",
            Self::FailClosed => "fail_closed",
            Self::ManualDirect => "manual_direct",
            Self::ApprovedFailover => "approved_failover",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub description: String,
    pub policy: RoutePolicy,
    pub proxy_id: Option<String>,
    pub failover_proxy_id: Option<String>,
    pub created_at: String,
    pub last_used_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub policy: RoutePolicy,
    #[serde(default)]
    pub proxy_id: Option<String>,
    #[serde(default)]
    pub failover_proxy_id: Option<String>,
}

impl EnvironmentInput {
    pub fn validate(&mut self) -> Result<()> {
        self.name = clean_name("the environment name", &self.name)?;
        self.description = clean_text("the description", &self.description, 500)?;
        for id in [&mut self.proxy_id, &mut self.failover_proxy_id] {
            if id.as_deref() == Some("") {
                *id = None;
            }
        }
        match self.policy {
            RoutePolicy::ManualDirect if self.proxy_id.is_some() => {
                return Err(Error::invalid("a direct environment cannot have a proxy; choose another policy"));
            }
            RoutePolicy::ManualDirect => {}
            _ if self.proxy_id.is_none() => {
                return Err(Error::invalid("this policy needs a proxy"));
            }
            RoutePolicy::ApprovedFailover
                if self.failover_proxy_id.is_none() || self.failover_proxy_id == self.proxy_id =>
            {
                return Err(Error::invalid("choose a second, different proxy as the approved failover"));
            }
            _ => {}
        }
        if self.policy != RoutePolicy::ApprovedFailover {
            self.failover_proxy_id = None;
        }
        Ok(())
    }
}

const COLUMNS: &str = "id, name, description, policy, proxy_id, failover_proxy_id, created_at, last_used_at";

fn read(row: &Row) -> rusqlite::Result<Environment> {
    let policy: String = row.get(3)?;
    Ok(Environment {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        // Unknown values cannot pass the CHECK constraint; the strictest policy is the safe default.
        policy: RoutePolicy::ALL.into_iter().find(|p| p.as_str() == policy).unwrap_or(RoutePolicy::ProxyRequired),
        proxy_id: row.get(4)?,
        failover_proxy_id: row.get(5)?,
        created_at: row.get(6)?,
        last_used_at: row.get(7)?,
    })
}

pub fn list(db: &Db) -> Result<Vec<Environment>> {
    let connection = db.lock();
    let mut statement = connection.prepare_cached(&format!("SELECT {COLUMNS} FROM environments ORDER BY name"))?;
    let rows = statement.query_map([], read)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get(db: &Db, id: &str) -> Result<Environment> {
    db.lock()
        .query_row(&format!("SELECT {COLUMNS} FROM environments WHERE id = ?1"), [id], read)
        .optional()?
        .ok_or_else(|| Error::not_found("environment"))
}

pub fn create(db: &Db, input: &EnvironmentInput) -> Result<Environment> {
    let id = new_id();
    db.lock().execute(
        "INSERT INTO environments (id, name, description, policy, proxy_id, failover_proxy_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            id,
            input.name,
            input.description,
            input.policy.as_str(),
            input.proxy_id,
            input.failover_proxy_id,
            now()
        ],
    )?;
    get(db, &id)
}

pub fn update(db: &Db, id: &str, input: &EnvironmentInput) -> Result<Environment> {
    let changed = db.lock().execute(
        "UPDATE environments SET name = ?2, description = ?3, policy = ?4, proxy_id = ?5, failover_proxy_id = ?6
         WHERE id = ?1",
        params![id, input.name, input.description, input.policy.as_str(), input.proxy_id, input.failover_proxy_id],
    )?;
    expect_change(changed, "environment")?;
    get(db, id)
}

pub fn delete(db: &Db, id: &str) -> Result<()> {
    let changed = db.lock().execute("DELETE FROM environments WHERE id = ?1", [id])?;
    expect_change(changed, "environment")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(policy: RoutePolicy, proxy: Option<&str>, failover: Option<&str>) -> EnvironmentInput {
        EnvironmentInput {
            name: " work ".into(),
            description: String::new(),
            policy,
            proxy_id: proxy.map(Into::into),
            failover_proxy_id: failover.map(Into::into),
        }
    }

    #[test]
    fn policies_need_matching_proxies() {
        use RoutePolicy::*;
        assert!(input(ProxyRequired, None, None).validate().is_err());
        assert!(input(ManualDirect, Some("p"), None).validate().is_err());
        assert!(input(ApprovedFailover, Some("p"), Some("p")).validate().is_err());
        assert!(input(ApprovedFailover, Some("p"), Some("q")).validate().is_ok());
        let mut required = input(ProxyRequired, Some("p"), Some("q"));
        required.validate().unwrap();
        assert_eq!((required.name.as_str(), required.failover_proxy_id), ("work", None));
    }

    #[test]
    fn names_are_unique_and_unknown_proxies_rejected() {
        let db = Db::in_memory().unwrap();
        let direct = input(RoutePolicy::ManualDirect, None, None);
        create(&db, &direct).unwrap();
        assert!(create(&db, &direct).is_err());
        let mut bad = input(RoutePolicy::ProxyRequired, Some("missing"), None);
        bad.name = "other".into();
        assert!(create(&db, &bad).is_err());
    }
}
