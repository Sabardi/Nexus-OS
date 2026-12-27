//! Resource history, API statistics and alerts about nodes and gateways.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc, Mutex,
    },
    time::Duration,
};

use nexus_agent::metrics::{Collector, Metrics};
use nexus_core::{now, store, Result};
use serde::Serialize;

use super::{lock, App};

const INTERVAL: Duration = Duration::from_secs(5);
/// Ten minutes of history.
const HISTORY: usize = 120;

#[derive(Debug, Clone, Serialize)]
pub struct Sample {
    pub at: String,
    #[serde(flatten)]
    pub metrics: Metrics,
}

#[derive(Default)]
pub struct Monitor {
    history: Mutex<VecDeque<Sample>>,
    profile_memory: Mutex<HashMap<String, u64>>,
    requests: AtomicU64,
    errors: AtomicU64,
    total_us: AtomicU64,
}

#[derive(Debug, Serialize)]
pub struct ApiStats {
    pub requests: u64,
    pub errors: u64,
    pub average_ms: f64,
}

impl Monitor {
    pub fn history(&self) -> Vec<Sample> {
        lock(&self.history).iter().cloned().collect()
    }

    pub fn profile_memory(&self, id: &str) -> Option<u64> {
        lock(&self.profile_memory).get(id).copied()
    }

    pub fn record_request(&self, elapsed: Duration, server_error: bool) {
        self.requests.fetch_add(1, Relaxed);
        self.errors.fetch_add(server_error.into(), Relaxed);
        self.total_us.fetch_add(elapsed.as_micros() as u64, Relaxed);
    }

    pub fn api(&self) -> ApiStats {
        let requests = self.requests.load(Relaxed);
        ApiStats {
            requests,
            errors: self.errors.load(Relaxed),
            average_ms: self.total_us.load(Relaxed) as f64 / 1000.0 / requests.max(1) as f64,
        }
    }
}

/// What the previous round saw, to alert on changes only.
#[derive(Default)]
struct Watch {
    online: HashSet<String>,
    gateway_failures: HashMap<String, u64>,
}

impl App {
    pub async fn monitor_loop(self: Arc<Self>) {
        let mut collector = Collector::default();
        let mut watch = Watch::default();
        loop {
            tokio::select! {
                () = self.shutdown.cancelled() => return,
                () = tokio::time::sleep(INTERVAL) => {}
            }
            // Reading the process table takes a while on busy systems.
            let sampled = tokio::task::spawn_blocking(move || {
                let metrics = collector.sample();
                (collector, metrics)
            })
            .await;
            let Ok((returned, metrics)) = sampled else {
                tracing::error!("resource monitoring stopped unexpectedly");
                return;
            };
            collector = returned;
            let running = self.profiles.running();
            *lock(&self.monitor.profile_memory) = running
                .iter()
                .filter_map(|(id, status)| Some((id.clone(), collector.tree_memory(status.pid?))))
                .collect();
            {
                let mut history = lock(&self.monitor.history);
                if history.len() == HISTORY {
                    history.pop_front();
                }
                history.push_back(Sample { at: now(), metrics });
            }
            if let Err(error) = self.check_alerts(&mut watch) {
                tracing::error!("monitoring: {error}");
            }
        }
    }

    fn check_alerts(&self, watch: &mut Watch) -> Result<()> {
        let nodes = store::nodes::list(&self.db)?;
        for node in nodes.iter().filter(|node| !node.online && watch.online.contains(&node.id)) {
            self.notify("warning", "node", &format!("Node {} stopped reporting", node.name));
        }
        watch.online = nodes.into_iter().filter(|node| node.online).map(|node| node.id).collect();

        let mut failures = HashMap::new();
        for (id, status) in self.profiles.running() {
            let Some(gateway) = status.gateway else { continue };
            let before = watch.gateway_failures.get(&id).copied().unwrap_or(0);
            let proxy_down = gateway.last_error.as_deref().is_some_and(|error| error.starts_with("proxy "));
            if gateway.failed > before && proxy_down {
                let name = store::profiles::get(&self.db, &id)?.name;
                self.notify(
                    "critical",
                    "proxy",
                    &format!("{name}: the proxy has a problem. Failed traffic was blocked, not sent directly."),
                );
            }
            failures.insert(id, gateway.failed);
        }
        watch.gateway_failures = failures;
        Ok(())
    }
}
