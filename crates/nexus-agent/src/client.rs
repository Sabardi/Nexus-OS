//! Enrollment and the heartbeat loop.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use nexus_core::{
    secrets::{write_private_file, Sensitive},
    Error, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    actions::Host,
    capabilities::{self, Capability, Status},
    metrics::Collector,
    protocol::{
        generate_key, key_from_hex, public_hex, CommandResult, EnrollRequest, EnrollResponse, Heartbeat,
        HeartbeatReply, RequestProof, SignedCommand, ENROLL_PATH, HEADERS, HEARTBEAT_PATH,
    },
    VERSION,
};

const INTERVAL: Duration = Duration::from_secs(10);
/// Report more often for a while after a command, so that the next one is quick.
const BUSY_INTERVAL: Duration = Duration::from_secs(2);
const BUSY_TIME: Duration = Duration::from_secs(120);
const MAX_BACKOFF: Duration = Duration::from_secs(300);
const REMEMBERED_COMMANDS: usize = 256;

#[derive(Serialize, Deserialize)]
struct Identity {
    controller: String,
    node_id: String,
    controller_key: String,
    private_key: String,
    ca_file: Option<PathBuf>,
}

fn identity_path(data_dir: &Path) -> PathBuf {
    data_dir.join("agent.key.json")
}

/// Address of the controller this computer is enrolled with.
pub fn controller(data_dir: &Path) -> Option<String> {
    let text = std::fs::read(identity_path(data_dir)).ok()?;
    serde_json::from_slice::<Identity>(&text).ok().map(|identity| identity.controller)
}

/// Remove the identity, so that this computer can no longer report.
pub fn forget(data_dir: &Path) -> Result<()> {
    match std::fs::remove_file(identity_path(data_dir)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn http_client(ca_file: Option<&Path>) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none());
    if let Some(path) = ca_file {
        let certificate = reqwest::Certificate::from_pem(&std::fs::read(path)?)
            .map_err(|_| Error::invalid("the CA file is not a PEM certificate"))?;
        // Trust only the given authority, not the public ones.
        builder = builder.tls_built_in_root_certs(false).add_root_certificate(certificate);
    }
    builder.build().map_err(|e| Error::internal(e.to_string()))
}

fn check_controller(address: &str) -> Result<String> {
    let url = reqwest::Url::parse(address).map_err(|_| Error::invalid("the controller address is invalid"))?;
    let local = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
    if url.scheme() != "https" && !(url.scheme() == "http" && local) {
        return Err(Error::invalid("the controller address must start with https://"));
    }
    Ok(url.origin().ascii_serialization())
}

pub async fn enroll(
    data_dir: &Path,
    controller: &str,
    token: &str,
    name: &str,
    ca_file: Option<PathBuf>,
) -> Result<String> {
    let path = identity_path(data_dir);
    if path.exists() {
        return Err(Error::conflict(format!(
            "this computer is already enrolled; remove {} to start over",
            path.display()
        )));
    }
    let controller = check_controller(controller)?;
    let ca_file = ca_file.map(std::path::absolute).transpose()?;
    let key = generate_key();
    let request = EnrollRequest {
        token: token.into(),
        name: name.into(),
        os: os_name(),
        agent_version: VERSION.into(),
        public_key: public_hex(&key),
        capabilities: current_capabilities(),
    };
    let response = http_client(ca_file.as_deref())?
        .post(format!("{controller}{ENROLL_PATH}"))
        .json(&request)
        .send()
        .await
        .map_err(|e| Error::internal(format!("cannot reach the controller: {e}")))?;
    if !response.status().is_success() {
        let body: Value = response.json().await.unwrap_or_default();
        return Err(Error::invalid(body["error"]["message"].as_str().unwrap_or("enrollment was refused").to_owned()));
    }
    let reply: EnrollResponse = response.json().await.map_err(|e| Error::internal(e.to_string()))?;
    let identity = Identity {
        controller,
        node_id: reply.node_id.clone(),
        controller_key: reply.controller_key,
        private_key: hex::encode(key.to_bytes()),
        ca_file,
    };
    write_private_file(&path, &serde_json::to_vec_pretty(&identity)?)?;
    Ok(reply.node_id)
}

pub fn os_name() -> String {
    sysinfo::System::long_os_version().unwrap_or_else(|| std::env::consts::OS.into())
}

pub fn current_capabilities() -> Value {
    json!(capabilities::collect(&nexus_browser::detect::installed("")))
}

/// Report to the controller until the process ends. Network failures are
/// retried with growing pauses; a revoked node stops with an error.
pub async fn run(data_dir: &Path, host: Arc<dyn Host>) -> Result<()> {
    let text = std::fs::read(identity_path(data_dir))
        .map_err(|_| Error::invalid("this computer is not enrolled; run `nexus agent enroll` first"))?;
    let identity: Identity = serde_json::from_slice(&text)?;
    let key = key_from_hex(&Sensitive::new(identity.private_key.as_str()))
        .ok_or_else(|| Error::invalid("the agent identity file is damaged"))?;
    let client = http_client(identity.ca_file.as_deref())?;
    let capabilities = tokio::task::spawn_blocking(current_capabilities).await.unwrap_or_default();
    let mut collector = Collector::default();
    let mut results = Vec::new();
    let mut seen = VecDeque::new();
    let mut pause = INTERVAL;
    let mut busy_until = Instant::now();
    tracing::info!("agent connected to {} as node {}", identity.controller, identity.node_id);
    loop {
        let heartbeat = Heartbeat {
            agent_version: VERSION.into(),
            capabilities: with_control(&capabilities, host.allows_control()),
            metrics: collector.sample(),
            results: std::mem::take(&mut results),
        };
        match send(&client, &identity, &key, &heartbeat).await {
            Ok(reply) => {
                host.reported(None);
                if !reply.commands.is_empty() {
                    busy_until = Instant::now() + BUSY_TIME;
                }
                pause = if Instant::now() < busy_until { BUSY_INTERVAL } else { INTERVAL };
                for command in &reply.commands {
                    if let Some(result) = execute(command, &identity, &mut seen, host.as_ref()).await {
                        results.push(result);
                    }
                }
                if !results.is_empty() {
                    continue;
                }
            }
            Err(SendError::Rejected) => {
                return Err(Error::invalid("the controller no longer accepts this node; enroll it again"));
            }
            Err(SendError::Temporary(message)) => {
                host.reported(Some(&message));
                results = heartbeat.results;
                pause = (pause * 2).clamp(INTERVAL, MAX_BACKOFF);
                tracing::warn!("controller unavailable, next try in {} s: {message}", pause.as_secs());
            }
        }
        tokio::time::sleep(pause).await;
    }
}

/// Tell the controller whether it may start and stop things here.
fn with_control(capabilities: &Value, allowed: bool) -> Value {
    let mut all = capabilities.as_array().cloned().unwrap_or_default();
    let status = if allowed { Status::Supported } else { Status::Unsupported };
    let detail = if allowed { "Allowed by its owner" } else { "Not allowed by its owner" };
    all.push(json!(Capability { id: capabilities::REMOTE_CONTROL, status, detail: detail.into() }));
    Value::Array(all)
}

enum SendError {
    Rejected,
    Temporary(String),
}

async fn send(
    client: &reqwest::Client,
    identity: &Identity,
    key: &ed25519_dalek::SigningKey,
    heartbeat: &Heartbeat,
) -> std::result::Result<HeartbeatReply, SendError> {
    let temporary = |e: reqwest::Error| SendError::Temporary(e.to_string());
    let body = serde_json::to_vec(heartbeat).map_err(|e| SendError::Temporary(e.to_string()))?;
    let proof = RequestProof::sign(key, HEARTBEAT_PATH, &identity.node_id, &body);
    let values = [proof.node_id, proof.timestamp.to_string(), proof.nonce, proof.signature];
    let mut request = client
        .post(format!("{}{HEARTBEAT_PATH}", identity.controller))
        .header("content-type", "application/json")
        .body(body);
    for (name, value) in HEADERS.into_iter().zip(values) {
        request = request.header(name, value);
    }
    let response = request.send().await.map_err(temporary)?;
    if response.status() == reqwest::StatusCode::GONE {
        return Err(SendError::Rejected);
    }
    response.error_for_status().map_err(temporary)?.json().await.map_err(temporary)
}

async fn execute(
    command: &SignedCommand,
    identity: &Identity,
    seen: &mut VecDeque<String>,
    host: &dyn Host,
) -> Option<CommandResult> {
    let command = match command.open(&identity.controller_key, &identity.node_id) {
        Ok(command) => command,
        Err(reason) => {
            tracing::error!("refused a command: {reason}");
            return None;
        }
    };
    if seen.contains(&command.id) {
        tracing::error!("refused a repeated command");
        return None;
    }
    seen.push_back(command.id.clone());
    if seen.len() > REMEMBERED_COMMANDS {
        seen.pop_front();
    }
    tracing::info!("running command {}", command.action.as_str());
    let action = command.action;
    let output = if !action.needs_permission() {
        tokio::task::spawn_blocking(move || action.report())
            .await
            .unwrap_or_else(|_| Err("the command failed unexpectedly".into()))
    } else if host.allows_control() {
        host.control(action, command.target).await
    } else {
        Err("remote control is not allowed on this computer".into())
    };
    Some(match output {
        Ok(output) => CommandResult { id: command.id, ok: true, output },
        Err(error) => CommandResult { id: command.id, ok: false, output: json!({ "error": error }) },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_https_beyond_this_computer() {
        assert!(check_controller("http://nexus.example").is_err());
        assert!(check_controller("http://127.0.0.1.evil.example").is_err());
        assert_eq!(check_controller("https://nexus.example:7870/x").unwrap(), "https://nexus.example:7870");
        check_controller("http://127.0.0.1:7870").unwrap();
    }
}
