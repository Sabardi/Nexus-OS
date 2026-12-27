//! Typed access to the database, one module per subject.

pub mod automation;
pub mod devices;
pub mod environments;
pub mod inspections;
pub mod ip_inventory;
pub mod nodes;
pub mod notifications;
pub mod profiles;
pub mod proxies;
pub mod settings;

use crate::{Error, Result};

/// Trim a user-supplied label and check its length.
pub(crate) fn clean_name(what: &str, value: &str) -> Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 80 || value.chars().any(char::is_control) {
        return Err(Error::invalid(format!("{what} must have 1 to 80 characters")));
    }
    Ok(value.to_owned())
}

pub(crate) fn clean_text(what: &str, value: &str, max: usize) -> Result<String> {
    if value.chars().count() > max {
        return Err(Error::invalid(format!("{what} must have at most {max} characters")));
    }
    Ok(value.trim().to_owned())
}

/// Turn "no row changed" into a not-found error.
pub(crate) fn expect_change(changed: usize, what: &str) -> Result<()> {
    if changed == 0 {
        return Err(Error::not_found(what));
    }
    Ok(())
}
