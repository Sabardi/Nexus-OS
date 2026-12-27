//! Messages between agent and controller, and their signatures.
//!
//! Agent requests are signed with the node key; commands are signed with the
//! controller key and bound to one node, one id and a short lifetime.

use chrono::{DateTime, Duration, Utc};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use nexus_core::secrets::{random_bytes, random_token, Sensitive};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{actions::Action, metrics::Metrics};

pub const ENROLL_PATH: &str = "/agent/v1/enroll";
pub const HEARTBEAT_PATH: &str = "/agent/v1/heartbeat";
/// Accepted clock difference between agent and controller.
pub const MAX_SKEW_S: i64 = 60;

#[derive(Debug, Serialize, Deserialize)]
pub struct EnrollRequest {
    pub token: String,
    pub name: String,
    pub os: String,
    pub agent_version: String,
    pub public_key: String,
    pub capabilities: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EnrollResponse {
    pub node_id: String,
    pub controller_key: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Heartbeat {
    pub agent_version: String,
    pub capabilities: Value,
    pub metrics: Metrics,
    pub results: Vec<CommandResult>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CommandResult {
    pub id: String,
    pub ok: bool,
    pub output: Value,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HeartbeatReply {
    pub commands: Vec<SignedCommand>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub node_id: String,
    pub action: Action,
    /// The profile or proxy that the action is about.
    #[serde(default)]
    pub target: Option<String>,
    pub expires_at: DateTime<Utc>,
}

/// The payload stays a string, so both sides hash exactly the same bytes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedCommand {
    pub payload: String,
    pub signature: String,
}

pub fn generate_key() -> SigningKey {
    SigningKey::from_bytes(&random_bytes())
}

pub fn key_from_hex(text: &Sensitive) -> Option<SigningKey> {
    let bytes: [u8; 32] = hex::decode(text.expose()).ok()?.try_into().ok()?;
    Some(SigningKey::from_bytes(&bytes))
}

pub fn public_hex(key: &SigningKey) -> String {
    hex::encode(key.verifying_key().to_bytes())
}

fn verify(public_key: &str, message: &[u8], signature: &str) -> bool {
    let key = hex::decode(public_key)
        .ok()
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .and_then(|bytes| VerifyingKey::from_bytes(&bytes).ok());
    let signature = hex::decode(signature).ok().and_then(|bytes| Signature::from_slice(&bytes).ok());
    match (key, signature) {
        (Some(key), Some(signature)) => key.verify_strict(message, &signature).is_ok(),
        _ => false,
    }
}

pub fn valid_public_key(text: &str) -> bool {
    hex::decode(text)
        .ok()
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .is_some_and(|bytes| VerifyingKey::from_bytes(&bytes).is_ok_and(|key| !key.is_weak()))
}

/// Headers that authenticate one agent request.
#[derive(Debug, Clone)]
pub struct RequestProof {
    pub node_id: String,
    pub timestamp: i64,
    pub nonce: String,
    pub signature: String,
}

pub const HEADERS: [&str; 4] = ["x-nexus-node", "x-nexus-timestamp", "x-nexus-nonce", "x-nexus-signature"];

fn request_message(path: &str, node_id: &str, timestamp: i64, nonce: &str, body: &[u8]) -> Vec<u8> {
    let body = hex::encode(Sha256::digest(body));
    format!("nexus-agent-v1\n{path}\n{node_id}\n{timestamp}\n{nonce}\n{body}").into_bytes()
}

impl RequestProof {
    pub fn sign(key: &SigningKey, path: &str, node_id: &str, body: &[u8]) -> Self {
        let (timestamp, nonce) = (Utc::now().timestamp(), random_token());
        let signature = key.sign(&request_message(path, node_id, timestamp, &nonce, body));
        Self { node_id: node_id.into(), timestamp, nonce, signature: hex::encode(signature.to_bytes()) }
    }

    /// Check time and signature. The caller must also reject repeated nonces.
    pub fn verify(&self, public_key: &str, path: &str, body: &[u8]) -> bool {
        (Utc::now().timestamp() - self.timestamp).abs() <= MAX_SKEW_S
            && verify(
                public_key,
                &request_message(path, &self.node_id, self.timestamp, &self.nonce, body),
                &self.signature,
            )
    }
}

impl SignedCommand {
    pub fn new(key: &SigningKey, id: &str, node_id: &str, action: Action, target: Option<String>) -> Self {
        let command = Command {
            id: id.into(),
            node_id: node_id.into(),
            action,
            target,
            expires_at: Utc::now() + Duration::seconds(MAX_SKEW_S * 2),
        };
        let payload = serde_json::to_string(&command).unwrap_or_default();
        let signature = hex::encode(key.sign(payload.as_bytes()).to_bytes());
        Self { payload, signature }
    }

    /// Returns the command only if the controller signed it for this node and it is fresh.
    pub fn open(&self, controller_key: &str, node_id: &str) -> Result<Command, &'static str> {
        if !verify(controller_key, self.payload.as_bytes(), &self.signature) {
            return Err("invalid signature");
        }
        let command: Command = serde_json::from_str(&self.payload).map_err(|_| "unknown command")?;
        if command.node_id != node_id {
            return Err("addressed to another node");
        }
        if command.expires_at < Utc::now() {
            return Err("expired");
        }
        Ok(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_bound_to_key_and_node() {
        let key = generate_key();
        let command = SignedCommand::new(&key, "c1", "n1", Action::Ping, None);
        assert_eq!(command.open(&public_hex(&key), "n1").unwrap().action, Action::Ping);
        assert!(command.open(&public_hex(&key), "n2").is_err());
        assert!(command.open(&public_hex(&generate_key()), "n1").is_err());
        let mut forged = command.clone();
        forged.payload = forged.payload.replace("ping", "network_report");
        assert!(forged.open(&public_hex(&key), "n1").is_err());
        // Even a correctly signed unknown action is refused.
        let payload = command.payload.replace("ping", "shell");
        let signature = hex::encode(key.sign(payload.as_bytes()).to_bytes());
        assert_eq!(SignedCommand { payload, signature }.open(&public_hex(&key), "n1").unwrap_err(), "unknown command");
    }

    #[test]
    fn requests_are_bound_to_body_path_and_time() {
        let key = generate_key();
        let proof = RequestProof::sign(&key, "/a", "n", b"body");
        let public = public_hex(&key);
        assert!(proof.verify(&public, "/a", b"body"));
        assert!(!proof.verify(&public, "/b", b"body"));
        assert!(!proof.verify(&public, "/a", b"other"));
        let old = RequestProof { timestamp: proof.timestamp - 1000, ..proof };
        assert!(!old.verify(&public, "/a", b"body"));
    }
}
