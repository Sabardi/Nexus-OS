//! Structured logging: JSON lines on disk plus an in-memory window for the dashboard.

use std::{
    collections::VecDeque,
    fmt::Write as _,
    fs::File,
    io::Write as _,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use serde::Serialize;
use tracing::field::{Field, Visit};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt, EnvFilter, Layer};

use crate::{now, Error, Result};

const WINDOW: usize = 2000;
const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub struct LogLine {
    pub at: String,
    pub severity: &'static str,
    pub module: String,
    pub message: String,
}

#[derive(Clone, Default)]
pub struct LogBuffer(Arc<Mutex<VecDeque<LogLine>>>);

impl LogBuffer {
    fn push(&self, line: LogLine) {
        let mut lines = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() == WINDOW {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    /// Newest first. `severity` is the least severe level to include.
    pub fn query(&self, severity: &str, search: &str, limit: usize) -> Vec<LogLine> {
        let threshold = rank(severity);
        let search = search.to_lowercase();
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .rev()
            .filter(|line| rank(line.severity) <= threshold)
            .filter(|line| {
                search.is_empty()
                    || line.message.to_lowercase().contains(&search)
                    || line.module.to_lowercase().contains(&search)
            })
            .take(limit)
            .cloned()
            .collect()
    }
}

fn rank(severity: &str) -> u8 {
    match severity {
        "error" => 0,
        "warn" => 1,
        "info" => 2,
        "debug" => 3,
        _ => 4,
    }
}

struct RotatingFile {
    path: PathBuf,
    file: File,
    written: u64,
}

impl RotatingFile {
    fn open(path: PathBuf) -> std::io::Result<Self> {
        let file = File::options().create(true).append(true).open(&path)?;
        let written = file.metadata()?.len();
        Ok(Self { path, file, written })
    }

    fn write(&mut self, line: &str) -> std::io::Result<()> {
        if self.written > MAX_FILE_BYTES {
            std::fs::rename(&self.path, self.path.with_extension("old.jsonl"))?;
            *self = Self::open(self.path.clone())?;
        }
        self.file.write_all(line.as_bytes())?;
        self.written += line.len() as u64;
        Ok(())
    }
}

struct NexusLayer {
    buffer: LogBuffer,
    file: Mutex<RotatingFile>,
}

#[derive(Default)]
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = if field.name() == "message" {
            write!(self.0, "{value:?}")
        } else {
            write!(self.0, " {}={value:?}", field.name())
        };
    }
}

impl<S: tracing::Subscriber> Layer<S> for NexusLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
        let mut message = Message::default();
        event.record(&mut message);
        let severity = match *event.metadata().level() {
            tracing::Level::ERROR => "error",
            tracing::Level::WARN => "warn",
            tracing::Level::INFO => "info",
            tracing::Level::DEBUG => "debug",
            tracing::Level::TRACE => "trace",
        };
        let line = LogLine {
            at: now(),
            severity,
            module: event.metadata().target().to_owned(),
            message: message.0.trim_start().to_owned(),
        };
        if let Ok(mut json) = serde_json::to_string(&line) {
            json.push('\n');
            // A full disk must not take the application down; the window still has the line.
            let _ = self.file.lock().unwrap_or_else(PoisonError::into_inner).write(&json);
        }
        self.buffer.push(line);
    }
}

/// Install the global subscriber. Call once per process.
pub fn init(data_dir: &Path, level: &str) -> Result<LogBuffer> {
    let dir = data_dir.join("logs");
    crate::config::create_private_dir(&dir)?;
    let buffer = LogBuffer::default();
    let layer = NexusLayer { buffer: buffer.clone(), file: Mutex::new(RotatingFile::open(dir.join("nexus.jsonl"))?) };
    let filter = EnvFilter::try_new(format!("warn,nexus={level},{level_targets}", level_targets = targets(level)))
        .map_err(|_| Error::invalid("logging.level must be error, warn, info, debug or trace"))?;
    tracing_subscriber::registry()
        .with(filter)
        .with(layer)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr).with_target(false))
        .try_init()
        .map_err(|_| Error::internal("logging is already initialised"))?;
    Ok(buffer)
}

fn targets(level: &str) -> String {
    ["core", "net", "browser", "agent", "controller", "cli", "proxy", "automation"]
        .map(|name| format!("nexus_{name}={level}"))
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_filters_by_severity_and_text() {
        let buffer = LogBuffer::default();
        for (severity, message) in [("info", "proxy started"), ("error", "proxy failed"), ("info", "login")] {
            buffer.push(LogLine { at: now(), severity, module: "nexus".into(), message: message.into() });
        }
        assert_eq!(buffer.query("info", "PROXY", 10).len(), 2);
        assert_eq!(buffer.query("warn", "", 10)[0].message, "proxy failed");
        assert_eq!(buffer.query("info", "", 1)[0].message, "login");
    }
}
