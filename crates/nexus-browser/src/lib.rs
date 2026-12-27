//! Browser runtime: finds installed browsers, starts them with isolated data
//! and drives them for automation. NEXUS uses the browsers already installed
//! on the computer and does not modify or redistribute them.

pub mod automation;
pub mod backup;
pub mod capabilities;
mod cdp;
pub mod detect;
pub mod emulate;
pub mod launch;

pub use detect::{Browser, BrowserKind};
