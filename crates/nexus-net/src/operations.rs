//! Registry of network operations and the policy that applies to each.

use nexus_core::{Error, ErrorKind, Result};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Policy {
    /// Read-only; runs when a permitted user asks for it.
    Allowed,
    /// Runs only after the user confirms this specific action.
    RequiresApproval,
    /// NEXUS contains no code that can do this.
    Prohibited,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Operation {
    pub id: &'static str,
    pub title: &'static str,
    pub risk: Risk,
    pub policy: Policy,
    pub rollback: &'static str,
}

const fn op(id: &'static str, title: &'static str, risk: Risk, policy: Policy, rollback: &'static str) -> Operation {
    Operation { id, title, risk, policy, rollback }
}

pub const REGISTRY: &[Operation] = &[
    op("network.inspect", "Read network configuration", Risk::Low, Policy::Allowed, "Nothing to undo"),
    op("proxy.verify", "Test a proxy and its egress address", Risk::Low, Policy::Allowed, "Nothing to undo"),
    op("proxy.start", "Start a proxy instance", Risk::Medium, Policy::RequiresApproval, "Stop the instance"),
    op("proxy.stop", "Stop a proxy instance", Risk::Medium, Policy::RequiresApproval, "Start the instance again"),
    op(
        "firewall.add_proxy_rule",
        "Add a firewall rule for a proxy",
        Risk::High,
        Policy::Prohibited,
        "Not available in this version",
    ),
    op("route.change_default", "Change the default route", Risk::Critical, Policy::Prohibited, "Not applicable"),
    op("dns.change_management", "Change the management DNS", Risk::Critical, Policy::Prohibited, "Not applicable"),
    op("adapter.disable", "Disable a network adapter", Risk::Critical, Policy::Prohibited, "Not applicable"),
    op("rdp.restart_service", "Restart the RDP service", Risk::Critical, Policy::Prohibited, "Not applicable"),
    op("rdp.modify_firewall", "Modify RDP firewall rules", Risk::Critical, Policy::Prohibited, "Not applicable"),
    op(
        "ip.change_management",
        "Change the management IP address",
        Risk::Critical,
        Policy::Prohibited,
        "Not applicable",
    ),
];

/// Check an operation before running it. Unknown operations are refused.
pub fn authorize(id: &str, approved: bool) -> Result<&'static Operation> {
    let operation = REGISTRY
        .iter()
        .find(|operation| operation.id == id)
        .ok_or_else(|| Error::new(ErrorKind::Forbidden, format!("unknown network operation: {id}")))?;
    match operation.policy {
        Policy::Prohibited => Err(Error::new(ErrorKind::Forbidden, format!("{} is prohibited", operation.title))),
        Policy::RequiresApproval if !approved => {
            Err(Error::new(ErrorKind::ApprovalRequired, format!("{} needs your confirmation", operation.title)))
        }
        _ => Ok(operation),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn management_changes_are_refused_even_with_approval() {
        for id in [
            "route.change_default",
            "dns.change_management",
            "adapter.disable",
            "rdp.restart_service",
            "rdp.modify_firewall",
            "ip.change_management",
            "made.up",
        ] {
            assert_eq!(authorize(id, true).unwrap_err().kind, ErrorKind::Forbidden, "{id}");
        }
    }

    #[test]
    fn starting_a_proxy_needs_approval() {
        assert_eq!(authorize("proxy.start", false).unwrap_err().kind, ErrorKind::ApprovalRequired);
        authorize("proxy.start", true).unwrap();
        authorize("network.inspect", false).unwrap();
    }
}
