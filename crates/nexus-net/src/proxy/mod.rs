//! Built-in proxy engine: HTTP, HTTPS CONNECT and SOCKS5.

mod dial;
mod handshake;
mod server;
mod tls;

pub use dial::{is_internal, Credentials, DialError, Direct, Route, Target, Upstream};
pub use server::{start, Accept, ProxyHandle, ProxyOptions, StatsSnapshot};
pub use tls::Identity;
