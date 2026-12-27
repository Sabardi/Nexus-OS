//! Using the internet connection of one's own server: the server shares it
//! through an encrypted proxy, and another NEXUS connects with one code.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use nexus_core::{
    secrets::{random_token, Sensitive},
    store::{
        self,
        proxies::{valid_host, Protocol, Proxy, ProxyInput, ProxyKind},
    },
    Error, Result,
};
use nexus_net::{egress::EgressReport, operations, proxy::Identity};
use serde::{Deserialize, Serialize};

use super::App;

const PREFIX: &str = "nexus-server-";

/// Everything needed to connect. Whoever has it can use the connection.
#[derive(Serialize, Deserialize)]
struct Code {
    host: String,
    port: u16,
    protocol: Protocol,
    username: String,
    password: String,
    fingerprint: String,
}

impl Code {
    fn encode(&self) -> Result<Sensitive> {
        Ok(Sensitive::new(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(serde_json::to_vec(self)?))))
    }

    fn decode(text: &str) -> Result<Self> {
        // Chat programs and terminals wrap long lines.
        let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        text.strip_prefix(PREFIX)
            .and_then(|data| URL_SAFE_NO_PAD.decode(data).ok())
            .and_then(|data| serde_json::from_slice(&data).ok())
            .ok_or_else(|| Error::invalid("this is not a complete NEXUS server code; copy it again"))
    }
}

pub(super) fn identity_id(proxy_id: &str) -> String {
    format!("proxy-tls-{proxy_id}")
}

impl App {
    /// Start an encrypted proxy that other computers of the user can use.
    pub async fn share_connection(&self, name: &str, port: u16, approved: bool) -> Result<Proxy> {
        operations::authorize("proxy.start", approved)?;
        let identity = Identity::generate()?;
        let input = ProxyInput {
            username: "nexus".into(),
            autostart: true,
            tls_fingerprint: Some(identity.fingerprint),
            ..ProxyInput::new(name, ProxyKind::Local, Protocol::Http, "0.0.0.0", port)
        };
        let proxy = self.save_proxy(None, input, Some(Sensitive::new(random_token()))).await?;
        let started = match self.secrets.put_as(&identity_id(&proxy.id), &identity.pem) {
            Ok(()) => self.start_proxy(&proxy.id, true).await,
            Err(error) => Err(error),
        };
        if let Err(error) = started {
            // For example, the port is taken. Leave nothing half-made behind.
            self.delete_proxy(&proxy.id)?;
            return Err(error);
        }
        Ok(proxy)
    }

    /// The code for another computer, which reaches this one at `host`.
    pub fn share_code(&self, id: &str, host: &str) -> Result<Sensitive> {
        let proxy = store::proxies::get(&self.db, id)?;
        let host = host.trim();
        if !valid_host(host) {
            return Err(Error::invalid("the host must be a host name or IP address"));
        }
        let (ProxyKind::Local, Some(fingerprint), Some(credentials)) =
            (proxy.kind, proxy.tls_fingerprint.clone(), self.credentials(&proxy)?)
        else {
            return Err(Error::invalid("only a shared connection of this computer has a code"));
        };
        Code {
            host: host.to_owned(),
            port: proxy.port,
            protocol: proxy.protocol,
            username: credentials.username,
            password: credentials.password.expose().to_owned(),
            fingerprint,
        }
        .encode()
    }

    /// Add the server behind a code and check that it really works.
    pub async fn connect_server(&self, name: &str, code: &str, own: bool) -> Result<(Proxy, EgressReport)> {
        let code = Code::decode(code)?;
        if code.fingerprint.len() != 64 || !code.fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Error::invalid("this is not a complete NEXUS server code; copy it again"));
        }
        let input = ProxyInput {
            username: code.username,
            provider: "NEXUS".into(),
            ownership_confirmed: own,
            tls_fingerprint: Some(code.fingerprint),
            ..ProxyInput::new(name, ProxyKind::Remote, code.protocol, &code.host, code.port)
        };
        let proxy = self.save_proxy(None, input, Some(Sensitive::new(code.password))).await?;
        let report = self.verify_proxy(&proxy.id).await?;
        Ok((store::proxies::get(&self.db, &proxy.id)?, report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_survive_line_breaks_and_reject_rubbish() {
        let code = Code {
            host: "192.0.2.1".into(),
            port: 7880,
            protocol: Protocol::Http,
            username: "nexus".into(),
            password: "secret".into(),
            fingerprint: "ab".repeat(32),
        };
        let text = code.encode().unwrap().expose().to_owned();
        let wrapped = format!(" {}\r\n{} ", &text[..40], &text[40..]);
        assert_eq!(Code::decode(&wrapped).unwrap().password, "secret");
        assert!(Code::decode(&text[..60]).is_err());
        assert!(Code::decode("http://free-proxy.example").is_err());
    }
}
