//! Measuring instead of guessing: what a browser reports about itself, whether
//! that fits its configuration, and how the connection really behaves.
//!
//! Emulated values are always labelled as emulated. Nothing here claims or
//! measures whether a browser can be recognised by websites.

pub mod consistency;
pub mod device;
pub mod diagnostics;
pub mod inspection;
pub mod ip;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    Warning,
    Fail,
    /// Not enough information to decide.
    Unknown,
}

/// One checked statement. Texts are fixed, so that they can be translated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    pub outcome: Outcome,
    pub detail: String,
    /// What was measured, for example an address or a duration.
    pub found: String,
    /// Properties or measurements this result is based on.
    pub evidence: Vec<String>,
    pub recommendation: Option<String>,
}

impl Check {
    pub fn new(id: &str, outcome: Outcome, detail: &str) -> Self {
        Self {
            id: id.into(),
            outcome,
            detail: detail.into(),
            found: String::new(),
            evidence: Vec::new(),
            recommendation: None,
        }
    }

    #[must_use]
    pub fn found(mut self, found: impl Into<String>) -> Self {
        self.found = found.into();
        self
    }

    #[must_use]
    pub fn based_on(mut self, evidence: &[&str]) -> Self {
        self.evidence = evidence.iter().map(|id| (*id).to_owned()).collect();
        self
    }

    /// Advice, kept only if there is something to improve.
    #[must_use]
    pub fn advise(mut self, text: &str) -> Self {
        if matches!(self.outcome, Outcome::Warning | Outcome::Fail) {
            self.recommendation = Some(text.into());
        }
        self
    }
}
