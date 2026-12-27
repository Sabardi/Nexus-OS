//! Per-system collectors of network facts. Every command here only reads.

use crate::discovery::{ConnectionCounts, RemoteDesktop};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

pub use system::collect;

type Fact<T> = Result<T, String>;

pub struct Facts {
    pub gateways: Fact<Vec<String>>,
    pub routes: Fact<Vec<String>>,
    pub dns: Fact<Vec<String>>,
    pub remote_desktop: Fact<RemoteDesktop>,
    pub rdp_firewall: Fact<Vec<String>>,
    pub connections: Fact<ConnectionCounts>,
}
