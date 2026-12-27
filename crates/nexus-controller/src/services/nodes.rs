//! Controller side of the agent protocol.

use std::{collections::HashMap, sync::Mutex};

use chrono::Utc;
use ed25519_dalek::SigningKey;
use nexus_agent::{
    actions::Action,
    capabilities::{self, Status},
    protocol::{
        generate_key, key_from_hex, public_hex, valid_public_key, EnrollRequest, EnrollResponse, Heartbeat,
        HeartbeatReply, RequestProof, SignedCommand, HEARTBEAT_PATH, MAX_SKEW_S,
    },
};
use nexus_core::{
    audit::{self, Outcome},
    secrets::{SecretStore, Sensitive},
    store, Error, ErrorKind, Result,
};
use serde_json::json;

use super::{lock, App};

const KEY_ID: &str = "controller-signing-key";

pub struct NodeSecurity {
    key: SigningKey,
    /// Nonces seen within the accepted time window.
    nonces: Mutex<HashMap<String, i64>>,
}

impl NodeSecurity {
    pub fn open(secrets: &SecretStore) -> Result<Self> {
        let key = match secrets.get(KEY_ID)? {
            Some(stored) => {
                key_from_hex(&stored).ok_or_else(|| Error::internal("the controller signing key is damaged"))?
            }
            None => {
                let key = generate_key();
                secrets.put_as(KEY_ID, &Sensitive::new(hex::encode(key.to_bytes())))?;
                key
            }
        };
        Ok(Self { key, nonces: Mutex::default() })
    }

    fn first_use(&self, nonce: &str) -> bool {
        let now = Utc::now().timestamp();
        let mut nonces = lock(&self.nonces);
        nonces.retain(|_, seen| now - *seen <= MAX_SKEW_S * 2);
        nonces.insert(nonce.to_owned(), now).is_none()
    }
}

impl App {
    pub fn enroll_node(&self, request: &EnrollRequest) -> Result<EnrollResponse> {
        if !valid_public_key(&request.public_key) {
            return Err(Error::invalid("the node key is invalid"));
        }
        let node = store::nodes::enroll(
            &self.db,
            &request.token,
            &store::nodes::Enrollment {
                name: &request.name,
                os: &request.os,
                agent_version: &request.agent_version,
                public_key: &request.public_key,
                capabilities: &request.capabilities,
            },
        );
        let node = self.audited("agent", "node.enroll", &request.name, node)?;
        Ok(EnrollResponse { node_id: node.id, controller_key: public_hex(&self.nodes.key) })
    }

    /// `Ok(None)` means the node was removed and must stop reporting.
    pub fn heartbeat(&self, proof: &RequestProof, body: &[u8]) -> Result<Option<HeartbeatReply>> {
        let node = match store::nodes::get(&self.db, &proof.node_id) {
            Err(error) if error.kind == ErrorKind::NotFound => return Ok(None),
            other => other?,
        };
        if !proof.verify(&node.public_key, HEARTBEAT_PATH, body) || !self.nodes.first_use(&proof.nonce) {
            return Err(Error::new(
                ErrorKind::Unauthorized,
                "invalid, expired or repeated agent request; check the clock",
            ));
        }
        let heartbeat: Heartbeat = serde_json::from_slice(body)?;
        store::nodes::heartbeat(
            &self.db,
            &node.id,
            &heartbeat.agent_version,
            &heartbeat.capabilities,
            &json!(heartbeat.metrics),
        )?;
        for result in &heartbeat.results {
            // An unknown or expired id is the agent's problem, not a reason to drop the heartbeat.
            if let Err(error) = store::nodes::finish_command(&self.db, &node.id, &result.id, result.ok, &result.output)
            {
                tracing::warn!("result from node {} ignored: {error}", node.name);
            }
        }
        let commands = store::nodes::take_commands(&self.db, &node.id)?
            .into_iter()
            .filter_map(|(id, action, target)| {
                Action::parse(&action).map(|action| SignedCommand::new(&self.nodes.key, &id, &node.id, action, target))
            })
            .collect();
        Ok(Some(HeartbeatReply { commands }))
    }

    pub fn queue_node_command(
        &self,
        actor: &str,
        node_id: &str,
        action: &str,
        target: Option<&str>,
    ) -> Result<store::nodes::NodeCommand> {
        let action = Action::parse(action).ok_or_else(|| Error::invalid("unknown node command"))?;
        let node = store::nodes::get(&self.db, node_id)?;
        let allowed = node.capabilities.as_array().is_some_and(|all| {
            all.iter().any(|c| c["id"] == capabilities::REMOTE_CONTROL && c["status"] == json!(Status::Supported))
        });
        if action.needs_permission() && !allowed {
            return Err(Error::invalid("remote control is not allowed on that computer; its owner can allow it there"));
        }
        if action.needs_target() != target.is_some() {
            return Err(Error::invalid("the command names no profile or proxy"));
        }
        let command = store::nodes::queue_command(&self.db, node_id, action.as_str(), target, actor)?;
        audit::record(&self.db, actor, "node.command", &node.name, Outcome::Success, action.as_str())?;
        Ok(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexus_core::db::Db;

    #[test]
    fn nonces_work_once_and_key_persists() {
        let secrets = SecretStore::with_key(Db::in_memory().unwrap(), [1; 32]);
        let first = NodeSecurity::open(&secrets).unwrap();
        assert!(first.first_use("a") && first.first_use("b") && !first.first_use("a"));
        assert_eq!(public_hex(&NodeSecurity::open(&secrets).unwrap().key), public_hex(&first.key));
    }
}
