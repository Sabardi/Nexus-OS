//! Foundation shared by every NEXUS component: configuration, storage,
//! secrets, authentication, authorization, audit and logging.

pub mod audit;
pub mod auth;
pub mod config;
pub mod db;
pub mod error;
pub mod logging;
pub mod mfa;
pub mod rbac;
pub mod secrets;
pub mod store;

pub use error::{Error, ErrorKind, Result};

/// Current time in the format stored in the database.
pub fn now() -> String {
    to_timestamp(chrono::Utc::now())
}

/// Fixed-width UTC timestamps, so that text comparison equals time comparison.
pub fn to_timestamp(at: chrono::DateTime<chrono::Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}
