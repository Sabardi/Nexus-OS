//! The complete list of commands a controller can send. All are read-only.
//! There is no command that runs a shell or an arbitrary program.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Ping,
    NetworkReport,
    BrowserReport,
}

impl Action {
    pub const ALL: [Self; 3] = [Self::Ping, Self::NetworkReport, Self::BrowserReport];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ping => "ping",
            Self::NetworkReport => "network_report",
            Self::BrowserReport => "browser_report",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.as_str() == name)
    }

    /// Blocking: the reports query the operating system.
    pub fn run(self) -> Result<Value, String> {
        match self {
            Self::Ping => Ok(json!({ "pong": nexus_core::now() })),
            Self::NetworkReport => serde_json::to_value(nexus_net::discovery::inspect()).map_err(|e| e.to_string()),
            Self::BrowserReport => {
                serde_json::to_value(nexus_browser::detect::installed("")).map_err(|e| e.to_string())
            }
        }
    }
}
