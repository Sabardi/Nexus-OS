//! Lifecycle of local proxy instances and access to all owned proxies.

use std::{collections::HashMap, net::IpAddr, sync::Mutex, time::Duration};

use nexus_core::{
    audit::{self, Outcome},
    secrets::Sensitive,
    store::{
        self,
        proxies::{Proxy, ProxyInput, ProxyKind},
    },
    Error, Result,
};
use nexus_net::{
    discovery, egress, operations,
    proxy::{self, Credentials, Direct, ProxyHandle, ProxyOptions, Route, StatsSnapshot, Upstream},
};
use serde::Serialize;

use super::{lock, network, share::identity_id, App};

#[derive(Default)]
pub struct ProxyRuntime {
    running: Mutex<HashMap<String, ProxyHandle>>,
    /// Starting and stopping happen one at a time.
    change: tokio::sync::Mutex<()>,
}

#[derive(Serialize)]
pub struct ProxyView {
    #[serde(flatten)]
    pub proxy: Proxy,
    pub has_password: bool,
    /// `running` or `stopped` for local instances, `external` for remote ones.
    pub status: &'static str,
    pub stats: Option<StatsSnapshot>,
}

impl ProxyRuntime {
    pub fn stats(&self, id: &str) -> Option<StatsSnapshot> {
        lock(&self.running).get(id).map(ProxyHandle::stats)
    }

    pub fn is_running(&self, id: &str) -> bool {
        lock(&self.running).contains_key(id)
    }

    pub async fn stop_all(&self) {
        let _change = self.change.lock().await;
        let handles: Vec<_> = lock(&self.running).drain().map(|(_, handle)| handle).collect();
        for handle in handles {
            handle.stop().await;
        }
    }
}

impl App {
    pub fn proxy_view(&self, proxy: Proxy) -> ProxyView {
        let stats = self.proxies.stats(&proxy.id);
        ProxyView {
            has_password: proxy.secret_id.is_some(),
            status: match (proxy.kind, &stats) {
                (ProxyKind::Remote, _) => "external",
                (ProxyKind::Local, Some(_)) => "running",
                (ProxyKind::Local, None) => "stopped",
            },
            stats,
            proxy,
        }
    }

    /// Create or update a proxy. `password`: `None` keeps the stored one.
    pub async fn save_proxy(
        &self,
        id: Option<&str>,
        mut input: ProxyInput,
        password: Option<Sensitive>,
    ) -> Result<Proxy> {
        let existing = id.map(|id| store::proxies::get(&self.db, id)).transpose()?;
        if existing.as_ref().is_some_and(|proxy| self.proxies.is_running(&proxy.id)) {
            return Err(Error::conflict("stop the proxy before changing it"));
        }
        let old_secret = existing.and_then(|proxy| proxy.secret_id);
        let password = password.filter(|p| !p.expose().is_empty());
        let keep_old = password.is_none() && !input.username.trim().is_empty();
        let has_password = password.is_some() || (keep_old && old_secret.is_some());
        let ports = self.protected_ports(&network::inspect().await?);
        input.validate(&ports, has_password)?;
        if password.as_ref().is_some_and(|p| p.expose().len() > 255) {
            return Err(Error::invalid("the proxy password is too long"));
        }
        let new_secret = password.map(|p| self.secrets.put(&p)).transpose()?;
        let secret = new_secret.clone().or_else(|| old_secret.clone().filter(|_| keep_old));
        match store::proxies::save(&self.db, id, &input, secret.as_deref()) {
            Ok(proxy) => {
                if let Some(old) = old_secret.filter(|old| Some(old) != secret.as_ref()) {
                    self.secrets.delete(&old)?;
                }
                Ok(proxy)
            }
            Err(error) => {
                if let Some(unused) = new_secret {
                    self.secrets.delete(&unused)?;
                }
                Err(error)
            }
        }
    }

    pub fn delete_proxy(&self, id: &str) -> Result<()> {
        let proxy = store::proxies::get(&self.db, id)?;
        if self.proxies.is_running(id) {
            return Err(Error::conflict("stop the proxy before deleting it"));
        }
        store::proxies::delete(&self.db, id)?;
        self.secrets.delete(&identity_id(id))?;
        proxy.secret_id.map_or(Ok(()), |secret| self.secrets.delete(&secret))
    }

    pub(super) fn credentials(&self, proxy: &Proxy) -> Result<Option<Credentials>> {
        let (Some(username), Some(secret_id)) = (&proxy.username, &proxy.secret_id) else { return Ok(None) };
        let password =
            self.secrets.get(secret_id)?.ok_or_else(|| Error::internal("the stored proxy password is missing"))?;
        Ok(Some(Credentials { username: username.clone(), password }))
    }

    /// How a browser gateway or a check connects to this proxy.
    pub fn upstream(&self, proxy: &Proxy) -> Result<Upstream> {
        let host = match (proxy.kind, proxy.host.parse::<IpAddr>()) {
            (ProxyKind::Local, Ok(ip)) if ip.is_unspecified() => {
                if ip.is_ipv4() {
                    "127.0.0.1".into()
                } else {
                    "::1".into()
                }
            }
            _ => proxy.host.clone(),
        };
        Ok(Upstream {
            name: proxy.name.clone(),
            protocol: proxy.protocol,
            host,
            port: proxy.port,
            credentials: self.credentials(proxy)?,
            tls_fingerprint: proxy.tls_fingerprint.clone(),
        })
    }

    pub async fn start_proxy(&self, id: &str, approved: bool) -> Result<()> {
        operations::authorize("proxy.start", approved)?;
        let _change = self.proxies.change.lock().await;
        let proxy = store::proxies::get(&self.db, id)?;
        if proxy.kind != ProxyKind::Local {
            return Err(Error::invalid("this proxy runs on another server and cannot be started from here"));
        }
        if self.proxies.is_running(id) {
            return Ok(());
        }
        let before = network::inspect().await?;
        // The RDP port may have changed since the proxy was saved.
        if self.protected_ports(&before).contains(&proxy.port) {
            return Err(Error::conflict(format!("port {} is reserved for management access", proxy.port)));
        }
        let own_addresses = discovery::own_addresses();
        let bind = proxy.egress_ip.as_deref().map(str::parse::<IpAddr>).transpose().ok().flatten();
        if let Some(ip) = bind.filter(|ip| !own_addresses.contains(ip)) {
            return Err(Error::invalid(format!("the egress address {ip} is not assigned to this computer")));
        }
        let host: IpAddr = proxy.host.parse().map_err(|_| Error::invalid("the listen address is invalid"))?;
        let tls = match &proxy.tls_fingerprint {
            Some(_) => {
                let identity = self.secrets.get(&identity_id(id))?;
                Some(identity.ok_or_else(|| Error::internal("the certificate of this connection is missing"))?)
            }
            None => None,
        };
        let handle = proxy::start(ProxyOptions {
            name: proxy.name.clone(),
            listen: (host, proxy.port).into(),
            accept: proxy.protocol.into(),
            auth: self.credentials(&proxy)?,
            tls,
            route: Route::Direct(Direct { bind, allow_private: proxy.allow_private_destinations, own_addresses }),
            max_connections: proxy.max_connections as usize,
            connect_timeout: Duration::from_secs(proxy.connect_timeout_s.into()),
            idle_timeout: Duration::from_secs(proxy.idle_timeout_s.into()),
        })
        .await?;
        lock(&self.proxies.running).insert(proxy.id.clone(), handle);
        let after = network::inspect().await?;
        self.report_changes(&format!("start proxy {}", proxy.name), &before.baseline().compare(&after.baseline()));
        Ok(())
    }

    pub async fn stop_proxy(&self, id: &str, approved: bool) -> Result<()> {
        operations::authorize("proxy.stop", approved)?;
        let _change = self.proxies.change.lock().await;
        let handle = lock(&self.proxies.running).remove(id);
        match handle {
            Some(handle) => handle.stop().await,
            None => {
                store::proxies::get(&self.db, id)?;
            }
        }
        Ok(())
    }

    /// Start the instances the user marked for automatic start. Ticking that
    /// option is the approval.
    pub async fn start_saved_proxies(&self) {
        let proxies = store::proxies::list(&self.db).unwrap_or_else(|error| {
            tracing::error!("could not read the saved proxies: {error}");
            Vec::new()
        });
        for proxy in proxies.into_iter().filter(|p| p.kind == ProxyKind::Local && p.autostart) {
            let result = self.start_proxy(&proxy.id, true).await;
            let (outcome, detail) = match &result {
                Ok(()) => (Outcome::Success, "automatic start"),
                Err(error) => {
                    self.notify("warning", "proxy", &format!("{} did not start: {error}", proxy.name));
                    (Outcome::Failure, error.message.as_str())
                }
            };
            if let Err(error) = audit::record(&self.db, "system", "proxy.start", &proxy.name, outcome, detail) {
                tracing::error!("could not write the audit log: {error}");
            }
        }
    }

    pub async fn verify_proxy(&self, id: &str) -> Result<egress::EgressReport> {
        let proxy = store::proxies::get(&self.db, id)?;
        if proxy.kind == ProxyKind::Local && !self.proxies.is_running(id) {
            return Err(Error::conflict("start the proxy before testing it"));
        }
        let report =
            egress::verify(&self.upstream(&proxy)?, &self.settings()?.egress_echo_url, proxy.egress_ip.as_deref())
                .await;
        store::proxies::save_check(&self.db, id, &report)?;
        Ok(report)
    }

    /// Check an inventory address: is it on this computer, and is it what the
    /// outside world sees when traffic leaves from it?
    pub async fn verify_ip(&self, id: &str) -> Result<store::ip_inventory::IpRecord> {
        let record = store::ip_inventory::get(&self.db, id)?;
        let address: IpAddr = record.address.parse().map_err(|_| Error::internal("invalid stored address"))?;
        let (health, detail, egress) = if !discovery::own_addresses().contains(&address) {
            ("failed", "This address is not assigned to any adapter of this computer".to_owned(), None)
        } else {
            match egress::direct_ip(&self.settings()?.egress_echo_url, Some(address)).await {
                Ok(ip) if ip == address => ("verified", "Traffic leaves through this address".to_owned(), Some(ip)),
                Ok(ip) => (
                    "mismatch",
                    format!("Traffic from this address leaves as {ip}, so it is translated by the network"),
                    Some(ip),
                ),
                Err(error) => ("failed", error.message, None),
            }
        };
        store::ip_inventory::save_health(&self.db, id, health, &detail, egress.map(|ip| ip.to_string()).as_deref())
    }
}
