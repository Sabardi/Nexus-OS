use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

use base64::Engine;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::Value;

use super::{Fact, Facts};

const SCRIPT: &str = include_str!("windows.ps1");
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Deserialize)]
struct RawFact {
    ok: bool,
    #[serde(default)]
    value: Value,
    #[serde(default)]
    error: String,
}

#[derive(Deserialize)]
struct RawFacts {
    gateways: RawFact,
    routes: RawFact,
    dns: RawFact,
    rdp_firewall: RawFact,
    remote_desktop: RawFact,
    connections: RawFact,
}

pub fn collect() -> Facts {
    match run() {
        Ok(raw) => Facts {
            gateways: list(raw.gateways),
            routes: list(raw.routes),
            dns: list(raw.dns),
            rdp_firewall: list(raw.rdp_firewall),
            remote_desktop: decode(raw.remote_desktop),
            connections: decode(raw.connections),
        },
        Err(error) => Facts {
            gateways: Err(error.clone()),
            routes: Err(error.clone()),
            dns: Err(error.clone()),
            rdp_firewall: Err(error.clone()),
            remote_desktop: Err(error.clone()),
            connections: Err(error),
        },
    }
}

fn run() -> Fact<RawFacts> {
    let root = std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    // UTF-16 in base64 avoids every quoting problem of the command line.
    let utf16: Vec<u8> = SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let output = Command::new(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand"])
        .arg(base64::engine::general_purpose::STANDARD.encode(utf16))
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("PowerShell could not be started: {e}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(text.trim().trim_start_matches('\u{feff}'))
        .map_err(|_| "PowerShell did not return network facts".to_owned())
}

fn decode<T: DeserializeOwned>(fact: RawFact) -> Fact<T> {
    if !fact.ok {
        return Err(fact.error);
    }
    serde_json::from_value(fact.value).map_err(|e| e.to_string())
}

/// PowerShell may unwrap a one-element array into its element.
fn list(fact: RawFact) -> Fact<Vec<String>> {
    match fact {
        RawFact { ok: true, value: Value::Null, .. } => Ok(Vec::new()),
        RawFact { ok: true, value: Value::String(one), .. } => Ok(vec![one]),
        other => decode(other),
    }
}
