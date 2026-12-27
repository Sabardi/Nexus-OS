//! Network inspection without blocking the async runtime.

use nexus_core::{store, Error, Result};
use nexus_net::discovery::{self, Baseline, Comparison, NetworkReport};

use super::App;

const BASELINE_KEY: &str = "network_baseline";

pub async fn inspect() -> Result<NetworkReport> {
    tokio::task::spawn_blocking(discovery::inspect).await.map_err(|_| Error::internal("the network inspection failed"))
}

impl App {
    /// Ports a proxy may not use, including the RDP port this computer really has.
    pub fn protected_ports(&self, report: &NetworkReport) -> Vec<u16> {
        let mut ports = self.config.network.protected_ports.clone();
        ports.push(self.config.server.port);
        ports.extend(report.remote_desktop.value().map(|rdp| rdp.port));
        ports.sort_unstable();
        ports.dedup();
        ports
    }

    pub fn saved_baseline(&self) -> Result<Option<Baseline>> {
        store::settings::get(&self.db, BASELINE_KEY)
    }

    pub async fn save_baseline(&self) -> Result<Baseline> {
        let baseline = inspect().await?.baseline();
        store::settings::set(&self.db, BASELINE_KEY, &baseline)?;
        Ok(baseline)
    }

    /// Verify after an operation that management settings are what they were.
    pub fn report_changes(&self, operation: &str, comparison: &Comparison) {
        if !comparison.unchecked.is_empty() {
            let unchecked = comparison.unchecked.join(", ");
            tracing::warn!(target: "nexus_net", "{operation}: could not read and compare {unchecked}");
        }
        if comparison.changes.is_empty() {
            tracing::info!(target: "nexus_net", "{operation}: no change in the management settings that were compared");
            return;
        }
        let names: Vec<_> = comparison.changes.iter().map(|change| change.setting.as_str()).collect();
        let message = format!("Management network settings changed during \"{operation}\": {}", names.join(", "));
        tracing::error!(target: "nexus_net", "{message}");
        self.notify("critical", "network", &message);
    }
}
