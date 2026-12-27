//! The complete list of commands a controller can send. There is no command
//! that runs a shell or an arbitrary program, and none that changes the
//! network, the firewall or RDP.

use std::{future::Future, pin::Pin};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Ping,
    NetworkReport,
    BrowserReport,
    /// Browser profiles and proxies of the node, with their state.
    Inventory,
    StartProfile,
    StopProfile,
    StartProxy,
    StopProxy,
}

impl Action {
    pub const ALL: [Self; 8] = [
        Self::Ping,
        Self::NetworkReport,
        Self::BrowserReport,
        Self::Inventory,
        Self::StartProfile,
        Self::StopProfile,
        Self::StartProxy,
        Self::StopProxy,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ping => "ping",
            Self::NetworkReport => "network_report",
            Self::BrowserReport => "browser_report",
            Self::Inventory => "inventory",
            Self::StartProfile => "start_profile",
            Self::StopProfile => "stop_profile",
            Self::StartProxy => "start_proxy",
            Self::StopProxy => "stop_proxy",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.as_str() == name)
    }

    /// Whether the node must have allowed remote control.
    pub fn needs_permission(self) -> bool {
        !matches!(self, Self::Ping | Self::NetworkReport | Self::BrowserReport)
    }

    /// Whether the command names one profile or proxy.
    pub fn needs_target(self) -> bool {
        self.needs_permission() && self != Self::Inventory
    }

    /// Run a command that only reads. Blocking: it asks the operating system.
    pub(crate) fn report(self) -> Result<Value, String> {
        match self {
            Self::Ping => Ok(json!({ "pong": nexus_core::now() })),
            Self::NetworkReport => serde_json::to_value(nexus_net::discovery::inspect()).map_err(|e| e.to_string()),
            Self::BrowserReport => {
                serde_json::to_value(nexus_browser::detect::installed("")).map_err(|e| e.to_string())
            }
            _ => Err("this command needs a running NEXUS".into()),
        }
    }
}

pub type Reply<'a> = Pin<Box<dyn Future<Output = Result<Value, String>> + Send + 'a>>;

/// The program that the agent runs in, and what it lets a controller do.
pub trait Host: Send + Sync {
    /// Whether the owner of this computer has allowed remote control.
    fn allows_control(&self) -> bool {
        false
    }

    /// Run a command for which [`Action::needs_permission`] is true.
    fn control(&self, _action: Action, _target: Option<String>) -> Reply<'_> {
        Box::pin(async { Err("this command needs a running NEXUS".into()) })
    }

    /// Called after every attempt to report, with the problem if it failed.
    fn reported(&self, _problem: Option<&str>) {}
}

/// `nexus agent run`: reports only.
pub struct Standalone;

impl Host for Standalone {}
