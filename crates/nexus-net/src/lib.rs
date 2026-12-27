//! Network engine of NEXUS OS.
//!
//! Everything here works at application level: sockets that NEXUS itself opens.
//! No code in this crate changes routes, DNS, adapters, firewall rules or
//! remote-access services. [`operations`] documents that boundary.

pub mod discovery;
pub mod egress;
pub mod operations;
mod platform;
pub mod proxy;
