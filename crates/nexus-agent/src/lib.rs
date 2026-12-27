//! The NEXUS agent. It connects out to its controller, reports status and
//! runs only the commands listed in [`actions`]. It opens no listening port.

pub mod actions;
pub mod capabilities;
pub mod client;
pub mod metrics;
pub mod protocol;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
