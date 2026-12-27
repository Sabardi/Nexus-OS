//! What this computer can do with this version of NEXUS.

use nexus_browser::Browser;
use serde::Serialize;

/// Reported by the agent, because it can change while it runs.
pub const REMOTE_CONTROL: &str = "remote_control";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Supported,
    Planned,
    Unsupported,
}

#[derive(Debug, Clone, Serialize)]
pub struct Capability {
    pub id: &'static str,
    pub status: Status,
    pub detail: String,
}

pub fn collect(browsers: &[Browser]) -> Vec<Capability> {
    let item = |id, status, detail: &str| Capability { id, status, detail: detail.to_owned() };
    let names: Vec<_> = browsers
        .iter()
        .map(|b| format!("{:?} {}", b.kind, b.version.as_deref().unwrap_or("")).trim().to_owned())
        .collect();
    let has_chromium = browsers.iter().any(|b| b.kind.is_chromium());
    vec![
        if names.is_empty() {
            item("browser", Status::Unsupported, "No supported browser found")
        } else {
            item("browser", Status::Supported, &names.join(", "))
        },
        item("proxy_engine", Status::Supported, "Built-in: HTTP, HTTPS CONNECT, SOCKS5 CONNECT"),
        if has_chromium {
            item("automation", Status::Supported, "Chromium family")
        } else {
            item("automation", Status::Unsupported, "Needs a Chromium-family browser")
        },
        item("resource_monitoring", Status::Supported, "CPU, memory, disk, network"),
        item("network_inspection", Status::Supported, "Read-only"),
        item("service_management", Status::Planned, "Run as a system service"),
        item("firewall_adapter", Status::Planned, "Rules for proxy ports only"),
        item("dns_policy", Status::Planned, "Per-environment DNS settings"),
        item("virtualization", Status::Unsupported, "Environments are browser profiles, not virtual machines"),
    ]
}
