//! Proof that a proxy works: the address that the outside world actually sees.

use std::{
    net::{IpAddr, Ipv4Addr},
    time::{Duration, Instant},
};

use nexus_core::{now, store::proxies::Protocol, Error, Result};
use serde::Serialize;

use crate::proxy::{self, Accept, DialError, ProxyOptions, Route, Target, Upstream};

const LIMIT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Serialize)]
pub struct EgressReport {
    pub ok: bool,
    pub checked_at: String,
    pub latency_ms: Option<u64>,
    pub egress_ip: Option<IpAddr>,
    pub expected_ip: Option<String>,
    /// `None` when no particular address is expected.
    pub matches_expected: Option<bool>,
    /// `None` when the proxy has no password.
    pub auth_enforced: Option<bool>,
    /// The proxy leaves through the same address as this computer's own traffic.
    pub same_as_direct: Option<bool>,
    pub problems: Vec<String>,
}

/// Percent-encode everything except unreserved characters.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn proxy_url(upstream: &Upstream) -> String {
    // `socks5h` leaves name resolution to the proxy, as the browser gateway does.
    let scheme = match upstream.protocol {
        Protocol::Http => "http",
        Protocol::Socks5 => "socks5h",
    };
    let auth = upstream
        .credentials
        .as_ref()
        .map_or_else(String::new, |c| format!("{}:{}@", encode(&c.username), encode(c.password.expose())));
    let host = if upstream.host.contains(':') { format!("[{}]", upstream.host) } else { upstream.host.clone() };
    format!("{scheme}://{auth}{host}:{}", upstream.port)
}

async fn ask(builder: reqwest::ClientBuilder, echo_url: &str) -> Result<IpAddr> {
    let client = builder
        .timeout(LIMIT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| Error::internal(e.to_string()))?;
    let mut response = client
        .get(echo_url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        // The URL can hold credentials, so it must not reach the message.
        .map_err(|e| Error::internal(describe(&e.without_url())))?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| Error::internal(e.without_url().to_string()))? {
        body.extend_from_slice(&chunk);
        if body.len() > 256 {
            break;
        }
    }
    String::from_utf8_lossy(&body)
        .trim()
        .parse()
        .map_err(|_| Error::internal("the egress check service did not answer with an IP address"))
}

fn describe(error: &reqwest::Error) -> String {
    let mut cause: &dyn std::error::Error = error;
    while let Some(next) = cause.source() {
        cause = next;
    }
    format!("request failed: {cause}")
}

/// The address used without any proxy, optionally from a given source address.
pub async fn direct_ip(echo_url: &str, bind: Option<IpAddr>) -> Result<IpAddr> {
    ask(reqwest::Client::builder().no_proxy().local_address(bind), echo_url).await
}

/// The address that websites see behind a proxy.
pub async fn proxy_ip(upstream: &Upstream, echo_url: &str) -> Result<IpAddr> {
    let ask_via = |url: String| async move {
        let proxy = reqwest::Proxy::all(url).map_err(|_| Error::invalid("the proxy address is invalid"))?;
        ask(reqwest::Client::builder().proxy(proxy), echo_url).await
    };
    if upstream.tls_fingerprint.is_none() {
        return ask_via(proxy_url(upstream)).await;
    }
    // The HTTP client cannot check a fingerprint, so it goes through a gateway like a browser does.
    let gateway = proxy::start(ProxyOptions {
        name: format!("test of {}", upstream.name),
        listen: (Ipv4Addr::LOCALHOST, 0).into(),
        accept: Accept::Http,
        auth: None,
        tls: None,
        route: Route::Upstreams(vec![upstream.clone()]),
        max_connections: 4,
        connect_timeout: LIMIT,
        idle_timeout: LIMIT,
    })
    .await?;
    let result = ask_via(format!("http://{}", gateway.address())).await;
    // The gateway knows better than the HTTP client what went wrong.
    let reason = gateway.stats().last_error;
    gateway.stop().await;
    result.map_err(|error| reason.map_or(error, Error::internal))
}

pub async fn verify(upstream: &Upstream, echo_url: &str, expected: Option<&str>) -> EgressReport {
    let mut problems = Vec::new();
    let started = Instant::now();
    let through = proxy_ip(upstream, echo_url).await;
    let elapsed = started.elapsed().as_millis() as u64;
    let (egress_ip, latency_ms) = match through {
        Ok(ip) => (Some(ip), Some(elapsed)),
        Err(error) => {
            problems.push(format!("No connection through the proxy: {}", error.message));
            (None, None)
        }
    };
    let matches_expected =
        egress_ip.zip(expected).map(|(ip, expected)| expected.parse::<IpAddr>().is_ok_and(|e| e == ip));
    if matches_expected == Some(false) {
        problems.push("Traffic leaves through a different address than configured".into());
    }
    let auth_enforced = match (&upstream.credentials, egress_ip) {
        (Some(_), Some(_)) => Some(rejects_anonymous(upstream, echo_url).await),
        _ => None,
    };
    if auth_enforced == Some(false) {
        problems.push("The proxy accepts connections without a password".into());
    }
    let same_as_direct = match egress_ip {
        Some(ip) => direct_ip(echo_url, None).await.ok().map(|direct| direct == ip),
        None => None,
    };
    EgressReport {
        ok: egress_ip.is_some() && problems.is_empty(),
        checked_at: now(),
        latency_ms,
        egress_ip,
        expected_ip: expected.map(str::to_owned),
        matches_expected,
        auth_enforced,
        same_as_direct,
        problems,
    }
}

fn echo_target(echo_url: &str) -> Option<Target> {
    let url = reqwest::Url::parse(echo_url).ok()?;
    Some(Target { host: url.host_str()?.trim_matches(['[', ']']).to_owned(), port: url.port_or_known_default()? })
}

async fn rejects_anonymous(upstream: &Upstream, echo_url: &str) -> bool {
    let Some(target) = echo_target(echo_url) else { return false };
    let anonymous = Upstream { credentials: None, ..upstream.clone() };
    matches!(anonymous.connect(&target, LIMIT).await, Err(DialError::Proxy(_)))
}

/// Check, before a browser starts, that a proxy answers and accepts our
/// credentials. An unreachable destination still proves that the proxy works.
pub async fn preflight(upstream: &Upstream, echo_url: &str, limit: Duration) -> std::result::Result<(), String> {
    let target = echo_target(echo_url).ok_or("the egress check address is invalid")?;
    match upstream.connect(&target, limit).await {
        Err(DialError::Proxy(message)) => Err(message),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::Credentials;
    use nexus_core::secrets::Sensitive;

    #[test]
    fn credentials_are_escaped() {
        let upstream = Upstream {
            name: "a".into(),
            protocol: Protocol::Socks5,
            host: "2001:db8::1".into(),
            port: 1080,
            credentials: Some(Credentials { username: "a@b".into(), password: Sensitive::new("p:/") }),
            tls_fingerprint: None,
        };
        assert_eq!(proxy_url(&upstream), "socks5h://a%40b:p%3A%2F@[2001:db8::1]:1080");
    }
}
