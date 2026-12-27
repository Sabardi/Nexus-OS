use std::time::Instant;

use serde::{Deserialize, Serialize};
use sysinfo::{Disks, Networks, Pid, ProcessRefreshKind, ProcessesToUpdate, System};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Metrics {
    pub cpu_percent: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub disk_used: u64,
    pub disk_total: u64,
    /// Bytes per second over all adapters except loopback.
    pub network_down: u64,
    pub network_up: u64,
    pub processes: usize,
    pub uptime_s: u64,
}

pub struct Collector {
    system: System,
    networks: Networks,
    last: Instant,
}

impl Default for Collector {
    fn default() -> Self {
        let mut system = System::new();
        system.refresh_cpu_usage();
        Self { system, networks: Networks::new_with_refreshed_list(), last: Instant::now() }
    }
}

impl Collector {
    /// Rates cover the time since the previous call.
    pub fn sample(&mut self) -> Metrics {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        self.networks.refresh(true);
        let seconds = self.last.elapsed().as_secs_f64().max(0.001);
        self.last = Instant::now();
        let (down, up) = self
            .networks
            .iter()
            .filter(|(_, data)| !data.ip_networks().iter().any(|network| network.addr.is_loopback()))
            .fold((0, 0), |(down, up), (_, data)| (down + data.received(), up + data.transmitted()));
        let disks = Disks::new_with_refreshed_list();
        // The largest disk stands for the computer; adding all would count shared volumes twice.
        let disk = disks.list().iter().max_by_key(|disk| disk.total_space());
        Metrics {
            cpu_percent: self.system.global_cpu_usage(),
            memory_used: self.system.used_memory(),
            memory_total: self.system.total_memory(),
            disk_used: disk.map_or(0, |d| d.total_space() - d.available_space()),
            disk_total: disk.map_or(0, sysinfo::Disk::total_space),
            network_down: (down as f64 / seconds) as u64,
            network_up: (up as f64 / seconds) as u64,
            processes: self.system.processes().len(),
            uptime_s: System::uptime(),
        }
    }

    /// Memory of a process and all its descendants, as of the last sample.
    pub fn tree_memory(&self, root: u32) -> u64 {
        let root = Pid::from_u32(root);
        let belongs = |mut pid: Pid| {
            // Bounded, in case parent links form a loop after a PID was reused.
            for _ in 0..64 {
                if pid == root {
                    return true;
                }
                match self.system.process(pid).and_then(sysinfo::Process::parent) {
                    Some(parent) => pid = parent,
                    None => return false,
                }
            }
            false
        };
        self.system
            .processes()
            .iter()
            // Threads appear as processes on Linux and would be counted repeatedly.
            .filter(|(pid, process)| process.thread_kind().is_none() && belongs(**pid))
            .map(|(pid, process)| own_memory(*pid, process))
            .sum()
    }
}

/// Memory of one process without counting pages that browser processes share
/// several times over. macOS has no cheap equivalent, so it reports all of it.
fn own_memory(pid: Pid, process: &sysinfo::Process) -> u64 {
    if cfg!(target_os = "linux") {
        let proportional = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok().and_then(|text| {
            let line = text.lines().find_map(|line| line.strip_prefix("Pss:"))?;
            line.split_whitespace().next()?.parse::<u64>().ok()
        });
        return proportional.map_or_else(|| process.memory(), |kib| kib * 1024);
    }
    if cfg!(windows) {
        // On Windows sysinfo reports the private commit size here.
        return process.virtual_memory();
    }
    process.memory()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_plausible() {
        let mut collector = Collector::default();
        let metrics = collector.sample();
        assert!(metrics.memory_total > 0 && metrics.memory_used <= metrics.memory_total);
        assert!(metrics.processes > 0);
        assert!(collector.tree_memory(std::process::id()) > 0);
    }
}
