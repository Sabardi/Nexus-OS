//! Read-only tests of name resolution and connections. Nothing is configured.

use std::{
    net::{IpAddr, SocketAddr},
    time::{Duration, Instant},
};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use nexus_net::proxy::Upstream;
use tokio::net::{lookup_host, TcpStream};

use crate::{ip, Check, Outcome};

const LIMIT: Duration = Duration::from_secs(6);
const MAX_RESOLVERS: usize = 4;

pub struct Subject<'a> {
    /// Test the direct connection if `None`.
    pub upstream: Option<&'a Upstream>,
    /// Address services that answer over IPv4 and over IPv6.
    pub v4_url: &'a str,
    pub v6_url: &'a str,
    /// Name servers that this computer is configured to use.
    pub resolvers: Result<Vec<String>, String>,
}

pub async fn run(subject: Subject<'_>) -> Vec<Check> {
    let mut checks = Vec::new();
    match &subject.resolvers {
        Ok(resolvers) if !resolvers.is_empty() => {
            checks.push(
                Check::new("dns_servers", Outcome::Pass, "This computer has name servers configured")
                    .found(resolvers.join(", ")),
            );
        }
        Ok(_) => checks.push(
            Check::new("dns_servers", Outcome::Warning, "This computer has no name servers configured")
                .advise("Check the network settings of the computer. NEXUS does not change them"),
        ),
        Err(reason) => {
            checks
                .push(Check::new("dns_servers", Outcome::Unknown, "The name servers could not be read").found(reason));
        }
    }
    let host = host_of(subject.v4_url);
    let (names, encrypted, addresses) = tokio::join!(
        resolve(&host),
        encrypted_dns(subject.resolvers.as_deref().unwrap_or_default()),
        ip::inspect(subject.upstream, subject.v4_url, subject.v6_url),
    );
    checks.extend(names);
    checks.extend(encrypted);
    match subject.upstream {
        None => {
            checks.push(connection("https_v4", &addresses.v4, true));
            checks.push(connection("https_v6", &addresses.v6, false));
        }
        Some(upstream) => {
            checks.push(reach(upstream).await);
            checks.push(connection("proxy_v4", &addresses.v4, true));
            checks.push(connection("proxy_v6", &addresses.v6, false));
            checks.push(if addresses.v4.address.is_some() || addresses.v6.address.is_some() {
                Check::new(
                    "proxy_dns",
                    Outcome::Pass,
                    "The proxy resolves website names itself, so this computer's name servers do not see them",
                )
            } else {
                Check::new("proxy_dns", Outcome::Unknown, "Name resolution by the proxy could not be tested")
            });
        }
    }
    checks
}

fn host_of(url: &str) -> String {
    reqwest::Url::parse(url).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default()
}

async fn resolve(host: &str) -> Vec<Check> {
    let started = Instant::now();
    let answer = tokio::time::timeout(LIMIT, lookup_host((host, 443))).await;
    let addresses: Vec<IpAddr> = match answer {
        Ok(Ok(addresses)) => addresses.map(|a| a.ip()).collect(),
        Ok(Err(_)) | Err(_) => {
            let detail = "This computer could not resolve the name of the test service";
            return vec![Check::new("dns_lookup", Outcome::Fail, detail)
                .found(host)
                .advise("Check the internet connection and the name servers of the computer")];
        }
    };
    let list = |v4: bool| {
        addresses.iter().filter(|a| a.is_ipv4() == v4).map(ToString::to_string).collect::<Vec<_>>().join(", ")
    };
    let family = |id: &str, v4: bool, yes: &str, no: &str| {
        let found = list(v4);
        let outcome = if found.is_empty() { Outcome::Unknown } else { Outcome::Pass };
        Check::new(id, outcome, if found.is_empty() { no } else { yes }).found(found)
    };
    vec![
        Check::new("dns_lookup", Outcome::Pass, "This computer resolves names")
            .found(format!("{host}, {} ms", started.elapsed().as_millis())),
        family("dns_v4", true, "Name lookups return IPv4 addresses", "The test name has no IPv4 address here"),
        family("dns_v6", false, "Name lookups return IPv6 addresses", "The test name has no IPv6 address here"),
    ]
}

/// Whether the configured name servers themselves offer encryption.
async fn encrypted_dns(resolvers: &[String]) -> Vec<Check> {
    let servers: Vec<IpAddr> = resolvers.iter().filter_map(|r| r.parse().ok()).take(MAX_RESOLVERS).collect();
    if servers.is_empty() {
        return Vec::new();
    }
    let (mut tls, mut https) = (Vec::new(), Vec::new());
    for server in servers {
        if connects(SocketAddr::new(server, 853)).await {
            tls.push(server.to_string());
        }
        if answers_https(server).await {
            https.push(server.to_string());
        }
    }
    let check = |id: &str, found: Vec<String>, yes: &str, no: &str| {
        // Not offering it is common and no fault, so it is only information.
        let outcome = if found.is_empty() { Outcome::Unknown } else { Outcome::Pass };
        Check::new(id, outcome, if found.is_empty() { no } else { yes }).found(found.join(", "))
    };
    vec![
        check(
            "dns_over_tls",
            tls,
            "A configured name server accepts DNS over TLS connections",
            "No configured name server offers DNS over TLS",
        ),
        check(
            "dns_over_https",
            https,
            "A configured name server answers DNS over HTTPS",
            "No configured name server offers DNS over HTTPS",
        ),
    ]
}

async fn connects(address: SocketAddr) -> bool {
    matches!(tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(address)).await, Ok(Ok(_)))
}

async fn answers_https(server: IpAddr) -> bool {
    // A query for the addresses of example.com, in DNS wire format.
    let mut query = vec![0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, 7];
    query.extend_from_slice(b"example\x03com\x00\x00\x01\x00\x01");
    let host = SocketAddr::new(server, 443);
    let Ok(client) = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build() else {
        return false;
    };
    let url = format!("https://{host}/dns-query?dns={}", URL_SAFE_NO_PAD.encode(query));
    client.get(url).header("accept", "application/dns-message").send().await.is_ok_and(|answer| {
        answer.status().is_success()
            && answer.headers().get("content-type").is_some_and(|kind| kind == "application/dns-message")
    })
}

async fn reach(upstream: &Upstream) -> Check {
    let started = Instant::now();
    let target = (upstream.host.as_str(), upstream.port);
    match tokio::time::timeout(LIMIT, TcpStream::connect(target)).await {
        Ok(Ok(_)) => Check::new("proxy_port", Outcome::Pass, "The proxy accepts connections").found(format!(
            "{}:{}, {} ms",
            upstream.host,
            upstream.port,
            started.elapsed().as_millis()
        )),
        Ok(Err(error)) => Check::new("proxy_port", Outcome::Fail, "The proxy refuses connections")
            .found(error.to_string())
            .advise("Check that the proxy runs on the server"),
        Err(_) => Check::new("proxy_port", Outcome::Fail, "The proxy does not answer in time")
            .found(format!("{}:{}", upstream.host, upstream.port))
            .advise("Usually the port is closed in the firewall of the server or its provider"),
    }
}

fn connection(id: &str, address: &ip::Address, required: bool) -> Check {
    let check = match (&address.address, required) {
        (Some(_), true) => Check::new(id, Outcome::Pass, "HTTPS over IPv4 works"),
        (Some(_), false) => Check::new(id, Outcome::Pass, "HTTPS over IPv6 works"),
        (None, true) => Check::new(id, Outcome::Fail, "HTTPS over IPv4 does not work")
            .advise("Check the internet connection, or the address of the test service in the settings"),
        (None, false) => Check::new(id, Outcome::Unknown, "There is no IPv6 connection. Many networks have none"),
    };
    let found = address.address.map(|ip| ip.to_string()).or_else(|| address.error.clone());
    check.found(found.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn failures_are_explained_and_nothing_is_guessed() {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        // Port 9 of loopback: nothing listens there.
        let url = "http://127.0.0.1:9/";
        let checks =
            run(Subject { upstream: None, v4_url: url, v6_url: url, resolvers: Err("no access".into()) }).await;
        let outcome = |id: &str| checks.iter().find(|c| c.id == id).unwrap().outcome;
        assert_eq!(outcome("dns_servers"), Outcome::Unknown);
        assert_eq!(outcome("https_v4"), Outcome::Fail);
        assert_eq!(outcome("https_v6"), Outcome::Unknown);
        assert!(checks.iter().all(|c| c.outcome != Outcome::Fail || c.recommendation.is_some()));
    }
}
