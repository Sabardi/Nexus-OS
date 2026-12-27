//! Read-only view of the computer's network, and comparison of its management
//! settings before and after an operation.

use std::{collections::BTreeMap, net::IpAddr};

use serde::{Deserialize, Serialize};

use crate::platform;

/// A part of the report. Missing data is stated, never guessed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", content = "value", rename_all = "snake_case")]
pub enum Section<T> {
    Available(T),
    Unavailable(String),
}

impl<T> Section<T> {
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Available(value) => Some(value),
            Self::Unavailable(_) => None,
        }
    }
}

impl<T> From<Result<T, String>> for Section<T> {
    fn from(result: Result<T, String>) -> Self {
        match result {
            Ok(value) => Self::Available(value),
            Err(reason) => Self::Unavailable(reason),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Adapter {
    pub name: String,
    pub mac: String,
    pub addresses: Vec<IpAddr>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteDesktop {
    pub port: u16,
    pub listening: bool,
    pub sessions: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionCounts {
    pub established: usize,
    pub listening: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct NetworkReport {
    pub os: &'static str,
    pub taken_at: String,
    pub adapters: Vec<Adapter>,
    pub gateways: Section<Vec<String>>,
    pub routes: Section<Vec<String>>,
    pub dns: Section<Vec<String>>,
    pub remote_desktop: Section<RemoteDesktop>,
    pub rdp_firewall: Section<Vec<String>>,
    pub connections: Section<ConnectionCounts>,
}

pub fn adapters() -> Vec<Adapter> {
    let networks = sysinfo::Networks::new_with_refreshed_list();
    let mut adapters: Vec<_> = networks
        .iter()
        .map(|(name, data)| {
            let mut addresses: Vec<_> = data.ip_networks().iter().map(|network| network.addr).collect();
            addresses.sort();
            Adapter { name: name.clone(), mac: data.mac_address().to_string(), addresses }
        })
        .collect();
    adapters.sort_by(|a, b| a.name.cmp(&b.name));
    adapters
}

pub fn own_addresses() -> Vec<IpAddr> {
    adapters().into_iter().flat_map(|adapter| adapter.addresses).collect()
}

/// Collect the full report. Runs only read-only queries; may take a few seconds on Windows.
pub fn inspect() -> NetworkReport {
    let facts = platform::collect();
    NetworkReport {
        os: std::env::consts::OS,
        taken_at: nexus_core::now(),
        adapters: adapters(),
        gateways: facts.gateways.into(),
        routes: facts.routes.into(),
        dns: facts.dns.into(),
        remote_desktop: facts.remote_desktop.into(),
        rdp_firewall: facts.rdp_firewall.into(),
        connections: facts.connections.into(),
    }
}

/// The settings that remote access depends on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    pub taken_at: String,
    pub settings: BTreeMap<String, String>,
    /// Settings that could not be read, so nothing may be concluded about them.
    #[serde(default)]
    pub unreadable: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Comparison {
    pub changes: Vec<Change>,
    /// Settings missing on either side, which were therefore not compared.
    pub unchecked: Vec<String>,
}

impl NetworkReport {
    pub fn baseline(&self) -> Baseline {
        let mut settings = BTreeMap::new();
        let mut unreadable = Vec::new();
        let mut list = |key: &str, section: &Section<Vec<String>>| {
            if let Some(values) = section.value() {
                let mut values = values.clone();
                values.sort();
                settings.insert(key.to_owned(), values.join(", "));
            } else {
                unreadable.push(key.to_owned());
            }
        };
        list("gateway", &self.gateways);
        list("dns", &self.dns);
        list("rdp_firewall", &self.rdp_firewall);
        if let Some(rdp) = self.remote_desktop.value() {
            settings.insert("rdp_port".into(), rdp.port.to_string());
            settings.insert("rdp_listening".into(), rdp.listening.to_string());
        } else {
            unreadable.extend(["rdp_port".into(), "rdp_listening".into()]);
        }
        for adapter in &self.adapters {
            // Temporary IPv6 addresses rotate by themselves and would raise false alarms.
            let addresses: Vec<_> =
                adapter.addresses.iter().filter(|ip| ip.is_ipv4()).map(ToString::to_string).collect();
            if !addresses.is_empty() {
                settings.insert(format!("adapter {}", adapter.name), addresses.join(", "));
            }
        }
        Baseline { taken_at: self.taken_at.clone(), settings, unreadable }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub setting: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl Baseline {
    pub fn compare(&self, after: &Self) -> Comparison {
        let mut unchecked: Vec<_> = self.unreadable.iter().chain(&after.unreadable).cloned().collect();
        unchecked.sort();
        unchecked.dedup();
        let mut keys: Vec<_> = self.settings.keys().chain(after.settings.keys()).collect();
        keys.sort();
        keys.dedup();
        let changes = keys
            .into_iter()
            .filter(|key| !unchecked.contains(key))
            .filter(|key| self.settings.get(*key) != after.settings.get(*key))
            .map(|key| Change {
                setting: key.clone(),
                before: self.settings.get(key).cloned(),
                after: after.settings.get(key).cloned(),
            })
            .collect();
        Comparison { changes, unchecked }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspection_works_and_is_stable() {
        let report = inspect();
        assert!(!report.adapters.is_empty());
        assert_eq!(report.baseline().compare(&inspect().baseline()).changes, vec![]);
    }

    #[test]
    fn changes_are_reported() {
        let make = |gateway: &str| Baseline {
            taken_at: String::new(),
            settings: BTreeMap::from([("gateway".into(), gateway.into()), ("dns".into(), "1.1.1.1".into())]),
            unreadable: Vec::new(),
        };
        let changes = make("10.0.0.1").compare(&make("10.0.0.2")).changes;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].after.as_deref(), Some("10.0.0.2"));
    }

    #[test]
    fn settings_that_could_not_be_read_are_not_called_unchanged() {
        let before = Baseline {
            taken_at: String::new(),
            settings: BTreeMap::from([("dns".into(), "1.1.1.1".into())]),
            unreadable: Vec::new(),
        };
        let after = Baseline { settings: BTreeMap::new(), unreadable: vec!["dns".into()], ..before.clone() };
        let comparison = before.compare(&after);
        assert!(comparison.changes.is_empty());
        assert_eq!(comparison.unchecked, ["dns"]);
    }
}
