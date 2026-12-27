//! This computer as a node of another NEXUS.

use std::sync::{Arc, Mutex};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use nexus_agent::{
    actions::{Action, Host, Reply},
    client,
};
use nexus_core::{
    secrets::Sensitive,
    store::{self, settings},
    Error, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::{lock, profiles::Start, App};

const PREFIX: &str = "nexus-node-";
const ALLOWED: &str = "remote_control";

#[derive(Default)]
pub struct Membership {
    agent: Mutex<Option<CancellationToken>>,
    problem: Mutex<Option<String>>,
}

/// Everything a computer needs to join: address, one-time token and authority.
#[derive(Serialize, Deserialize)]
struct Invitation {
    controller: String,
    token: String,
    ca: Option<String>,
}

#[derive(Serialize)]
pub struct MembershipView {
    /// Address of the controller, if this computer has joined one.
    controller: Option<String>,
    remote_control: bool,
    problem: Option<String>,
}

struct Node(Arc<App>);

impl Host for Node {
    fn allows_control(&self) -> bool {
        self.0.remote_control_allowed()
    }

    fn control(&self, action: Action, target: Option<String>) -> Reply<'_> {
        Box::pin(async move { self.0.controlled(action, target.as_deref()).await.map_err(|error| error.message) })
    }

    fn reported(&self, problem: Option<&str>) {
        *lock(&self.0.membership.problem) = problem.map(str::to_owned);
    }
}

impl App {
    /// The code that another computer pastes to join this NEXUS.
    pub fn invitation(&self, token: &str) -> Result<Sensitive> {
        let server = &self.config.server;
        let host = match server.allowed_hosts.first() {
            Some(host) => host.clone(),
            None if server.host.is_unspecified() => "localhost".into(),
            None => server.host.to_string(),
        };
        let host = if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host };
        let scheme = if self.config.tls().is_some() { "https" } else { "http" };
        // Written by `nexus tls-init`. A public certificate needs no extra authority.
        let ca = self.config.tls().and_then(|(cert, _)| std::fs::read_to_string(cert.with_file_name("ca.pem")).ok());
        let invitation =
            Invitation { controller: format!("{scheme}://{host}:{}", server.port), token: token.into(), ca };
        Ok(Sensitive::new(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(serde_json::to_vec(&invitation)?))))
    }

    pub fn membership(&self) -> MembershipView {
        MembershipView {
            controller: client::controller(&self.config.data_dir),
            remote_control: self.remote_control_allowed(),
            problem: lock(&self.membership.problem).clone(),
        }
    }

    pub async fn join(self: &Arc<Self>, code: &str, name: &str, remote_control: bool) -> Result<()> {
        let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let invitation: Invitation = code
            .strip_prefix(PREFIX)
            .and_then(|data| URL_SAFE_NO_PAD.decode(data).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .ok_or_else(|| Error::invalid("this is not a complete NEXUS node code; copy it again"))?;
        let data_dir = &self.config.data_dir;
        if client::controller(data_dir).is_some() {
            return Err(Error::conflict("this computer already belongs to another NEXUS; leave it first"));
        }
        let ca_file = match invitation.ca {
            Some(pem) => {
                let path = data_dir.join("controller-ca.pem");
                std::fs::write(&path, pem)?;
                Some(path)
            }
            None => None,
        };
        client::enroll(data_dir, &invitation.controller, &invitation.token, name, ca_file).await?;
        self.allow_remote_control(remote_control)?;
        self.start_agent();
        Ok(())
    }

    pub fn leave(&self) -> Result<()> {
        if let Some(agent) = lock(&self.membership.agent).take() {
            agent.cancel();
        }
        client::forget(&self.config.data_dir)?;
        *lock(&self.membership.problem) = None;
        self.allow_remote_control(false)
    }

    pub fn remote_control_allowed(&self) -> bool {
        // If in doubt, no.
        settings::get(&self.db, ALLOWED).ok().flatten().unwrap_or(false)
    }

    pub fn allow_remote_control(&self, allowed: bool) -> Result<()> {
        settings::set(&self.db, ALLOWED, &allowed)
    }

    /// Report to the controller in the background, if this computer has one.
    pub(super) fn start_agent(self: &Arc<Self>) {
        if client::controller(&self.config.data_dir).is_none() {
            return;
        }
        let stop = self.shutdown.child_token();
        if let Some(previous) = lock(&self.membership.agent).replace(stop.clone()) {
            previous.cancel();
        }
        let app = self.clone();
        tokio::spawn(async move {
            let host = Arc::new(Node(app.clone()));
            let result = tokio::select! {
                () = stop.cancelled() => return,
                result = client::run(&app.config.data_dir, host) => result,
            };
            if let Err(error) = result {
                tracing::error!("stopped reporting to the controller: {error}");
                *lock(&app.membership.problem) = Some(error.message);
            }
        });
    }

    /// Commands from the controller. The agent has checked the signature.
    async fn controlled(&self, action: Action, target: Option<&str>) -> Result<Value> {
        if !self.remote_control_allowed() {
            return Err(Error::invalid("remote control is not allowed on this computer"));
        }
        if action != Action::Inventory {
            let id = target.ok_or_else(|| Error::invalid("the command names no profile or proxy"))?;
            let name = match action {
                Action::StartProfile | Action::StopProfile => store::profiles::get(&self.db, id)?.name,
                _ => store::proxies::get(&self.db, id)?.name,
            };
            let result = match action {
                Action::StartProfile => self.start_profile(id, Start::default()).await.map(|_| ()),
                Action::StopProfile => self.profiles.stop(id).await,
                // The owner of this computer approved this when allowing remote control.
                Action::StartProxy => self.start_proxy(id, true).await,
                Action::StopProxy => self.stop_proxy(id, true).await,
                _ => Err(Error::invalid("unknown node command")),
            };
            self.audited("controller", &format!("remote.{}", action.as_str()), &name, result)?;
        }
        self.inventory()
    }

    fn inventory(&self) -> Result<Value> {
        let environments = store::environments::list(&self.db)?;
        let profiles: Vec<_> = store::profiles::list(&self.db, None)?
            .into_iter()
            .map(|profile| {
                let environment = environments.iter().find(|e| e.id == profile.environment_id);
                json!({
                    "id": profile.id,
                    "name": profile.name,
                    "environment": environment.map(|e| e.name.as_str()),
                    "status": self.profiles.status(&profile.id),
                })
            })
            .collect();
        let proxies: Vec<_> = store::proxies::list(&self.db)?
            .into_iter()
            .map(|proxy| self.proxy_view(proxy))
            .map(|view| json!({ "id": view.proxy.id, "name": view.proxy.name, "status": view.status }))
            .collect();
        Ok(json!({ "profiles": profiles, "proxies": proxies }))
    }
}
