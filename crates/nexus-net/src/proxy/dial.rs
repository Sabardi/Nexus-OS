//! Outgoing connections, either direct or through a chain-able upstream proxy.

use std::{
    fmt,
    net::{IpAddr, SocketAddr},
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use nexus_core::{secrets::Sensitive, store::proxies::Protocol};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpSocket, TcpStream},
    time::timeout,
};

use super::tls::{self, Stream};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub host: String,
    pub port: u16,
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.host.contains(':') {
            write!(f, "[{}]:{}", self.host, self.port)
        } else {
            write!(f, "{}:{}", self.host, self.port)
        }
    }
}

#[derive(Debug, Clone)]
pub struct Credentials {
    pub username: String,
    pub password: Sensitive,
}

impl Credentials {
    pub fn basic(&self) -> String {
        format!("Basic {}", BASE64.encode(format!("{}:{}", self.username, self.password.expose())))
    }
}

#[derive(Debug, Clone)]
pub struct Upstream {
    pub name: String,
    pub protocol: Protocol,
    pub host: String,
    pub port: u16,
    pub credentials: Option<Credentials>,
    /// Encrypt the connection and accept only the certificate with this fingerprint.
    pub tls_fingerprint: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Direct {
    /// Source address, which decides the egress IP on multi-address servers.
    pub bind: Option<IpAddr>,
    pub allow_private: bool,
    /// Addresses of this computer. Clients must not reach its management
    /// services (RDP, SSH, dashboard) through the proxy.
    pub own_addresses: Vec<IpAddr>,
}

#[derive(Debug, Clone)]
pub enum Route {
    Direct(Direct),
    /// Tried in order. The next one is used only if the proxy itself is
    /// unavailable. There is never a direct fallback.
    Upstreams(Vec<Upstream>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialError {
    /// The proxy is unreachable or rejected us.
    Proxy(String),
    /// The proxy (or this computer) could not reach the destination.
    Destination(String),
    /// Policy forbids the destination.
    Blocked(String),
}

impl fmt::Display for DialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Proxy(m) | Self::Destination(m) | Self::Blocked(m) => f.write_str(m),
        }
    }
}

/// How a plain `http://` request must be written on an opened connection.
pub enum HttpForm {
    Origin,
    /// Absolute form, for an upstream HTTP proxy, with its authorization header.
    Absolute(Option<String>),
}

impl Route {
    pub async fn connect(&self, target: &Target, limit: Duration) -> Result<Stream, DialError> {
        match self {
            Self::Direct(direct) => direct.connect(target, limit).await.map(|stream| Box::new(stream) as Stream),
            Self::Upstreams(upstreams) => {
                let mut last = DialError::Proxy("no proxy is configured".into());
                for upstream in upstreams {
                    match upstream.connect(target, limit).await {
                        Err(DialError::Proxy(message)) => last = DialError::Proxy(message),
                        other => return other,
                    }
                }
                Err(last)
            }
        }
    }

    pub async fn connect_http(&self, target: &Target, limit: Duration) -> Result<(Stream, HttpForm), DialError> {
        let Self::Upstreams(upstreams) = self else {
            return Ok((self.connect(target, limit).await?, HttpForm::Origin));
        };
        let mut last = DialError::Proxy("no proxy is configured".into());
        for upstream in upstreams {
            let attempt = match upstream.protocol {
                // Many HTTP proxies allow CONNECT only for port 443, so plain requests are forwarded.
                Protocol::Http => upstream
                    .open(limit)
                    .await
                    .map(|stream| (stream, HttpForm::Absolute(upstream.credentials.as_ref().map(Credentials::basic)))),
                Protocol::Socks5 => upstream.connect(target, limit).await.map(|stream| (stream, HttpForm::Origin)),
            };
            match attempt {
                Err(DialError::Proxy(message)) => last = DialError::Proxy(message),
                other => return other,
            }
        }
        Err(last)
    }
}

impl Direct {
    async fn connect(&self, target: &Target, limit: Duration) -> Result<TcpStream, DialError> {
        let resolved = timeout(limit, tokio::net::lookup_host((target.host.as_str(), target.port)))
            .await
            .map_err(|_| DialError::Destination("name lookup timed out".into()))?
            .map_err(|_| DialError::Destination("the host name could not be resolved".into()))?;
        let mut last = DialError::Destination("no usable address for the destination".into());
        for address in resolved {
            // Checked after resolution, so a public name cannot point inside.
            if !self.allow_private && (is_internal(address.ip()) || self.own_addresses.contains(&address.ip())) {
                last = DialError::Blocked("private and management addresses are blocked".into());
                continue;
            }
            if self.bind.is_some_and(|ip| ip.is_ipv4() != address.is_ipv4()) {
                continue;
            }
            match self.open(address, limit).await {
                Ok(stream) => {
                    let _ = stream.set_nodelay(true);
                    return Ok(stream);
                }
                Err(message) => last = DialError::Destination(message),
            }
        }
        Err(last)
    }

    async fn open(&self, address: SocketAddr, limit: Duration) -> Result<TcpStream, String> {
        let socket =
            if address.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() }.map_err(|e| e.to_string())?;
        if let Some(ip) = self.bind {
            socket
                .bind(SocketAddr::new(ip, 0))
                .map_err(|_| format!("the egress address {ip} is not assigned to this computer"))?;
        }
        timeout(limit, socket.connect(address))
            .await
            .map_err(|_| "the connection timed out".to_owned())?
            .map_err(|e| format!("connection failed: {e}"))
    }
}

impl Upstream {
    async fn open(&self, limit: Duration) -> Result<Stream, DialError> {
        let connect = async {
            let stream = TcpStream::connect((self.host.as_str(), self.port))
                .await
                .map_err(|e| DialError::Proxy(format!("proxy {} is unreachable: {e}", self.name)))?;
            let _ = stream.set_nodelay(true);
            match &self.tls_fingerprint {
                Some(fingerprint) => tls::connect(stream, fingerprint).await.map_err(|e| {
                    DialError::Proxy(format!("proxy {} could not prove that it is your server: {e}", self.name))
                }),
                None => Ok(Box::new(stream) as Stream),
            }
        };
        timeout(limit, connect).await.map_err(|_| DialError::Proxy(format!("proxy {} timed out", self.name)))?
    }

    pub async fn connect(&self, target: &Target, limit: Duration) -> Result<Stream, DialError> {
        let mut stream = self.open(limit).await?;
        let handshake = async {
            match self.protocol {
                Protocol::Http => self.http_connect(&mut stream, target).await,
                Protocol::Socks5 => self.socks5_connect(&mut stream, target).await,
            }
        };
        timeout(limit, handshake)
            .await
            .map_err(|_| DialError::Proxy(format!("proxy {} did not answer in time", self.name)))??;
        Ok(stream)
    }

    fn broken(&self) -> DialError {
        DialError::Proxy(format!("proxy {} closed the connection or sent an invalid answer", self.name))
    }

    fn rejected(&self) -> DialError {
        DialError::Proxy(format!("proxy {} rejected the username or password", self.name))
    }

    async fn http_connect(&self, stream: &mut Stream, target: &Target) -> Result<(), DialError> {
        let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
        if let Some(credentials) = &self.credentials {
            request.push_str(&format!("Proxy-Authorization: {}\r\n", credentials.basic()));
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).await.map_err(|_| self.broken())?;
        // Read byte by byte: whatever follows the header belongs to the tunnel.
        let mut head = Vec::with_capacity(256);
        while !head.ends_with(b"\r\n\r\n") {
            if head.len() > 8192 {
                return Err(self.broken());
            }
            head.push(stream.read_u8().await.map_err(|_| self.broken())?);
        }
        let status = String::from_utf8_lossy(&head).split_whitespace().nth(1).and_then(|s| s.parse::<u16>().ok());
        match status {
            Some(200..=299) => Ok(()),
            Some(407) => Err(self.rejected()),
            Some(code) => Err(DialError::Destination(format!(
                "{target} could not be reached through proxy {} (answer {code})",
                self.name
            ))),
            None => Err(self.broken()),
        }
    }

    async fn socks5_connect(&self, stream: &mut Stream, target: &Target) -> Result<(), DialError> {
        let io = |_| self.broken();
        let method = if self.credentials.is_some() { 2 } else { 0 };
        stream.write_all(&[5, 1, method]).await.map_err(io)?;
        let mut reply = [0; 2];
        stream.read_exact(&mut reply).await.map_err(io)?;
        if reply == [5, 0xff] {
            return Err(self.rejected());
        }
        if reply != [5, method] {
            return Err(self.broken());
        }
        if let Some(credentials) = &self.credentials {
            let (user, pass) = (credentials.username.as_bytes(), credentials.password.expose().as_bytes());
            let (Ok(user_len), Ok(pass_len)) = (u8::try_from(user.len()), u8::try_from(pass.len())) else {
                return Err(DialError::Proxy("the proxy username or password is too long".into()));
            };
            let mut message = vec![1, user_len];
            message.extend_from_slice(user);
            message.push(pass_len);
            message.extend_from_slice(pass);
            stream.write_all(&message).await.map_err(io)?;
            stream.read_exact(&mut reply).await.map_err(io)?;
            if reply[1] != 0 {
                return Err(self.rejected());
            }
        }
        let mut request = vec![5, 1, 0];
        match target.host.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            Ok(IpAddr::V6(ip)) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
            Err(_) => {
                // The proxy resolves the name, so no DNS query leaves this computer.
                let length = u8::try_from(target.host.len())
                    .map_err(|_| DialError::Destination("the host name is too long".into()))?;
                request.extend_from_slice(&[3, length]);
                request.extend_from_slice(target.host.as_bytes());
            }
        }
        request.extend_from_slice(&target.port.to_be_bytes());
        stream.write_all(&request).await.map_err(io)?;
        let mut head = [0; 4];
        stream.read_exact(&mut head).await.map_err(io)?;
        if head[1] != 0 {
            return Err(DialError::Destination(format!(
                "proxy {} could not reach the destination (SOCKS code {})",
                self.name, head[1]
            )));
        }
        let address_len = match head[3] {
            1 => 4,
            4 => 16,
            3 => stream.read_u8().await.map_err(io)? as usize,
            _ => return Err(self.broken()),
        };
        let mut rest = vec![0; address_len + 2];
        stream.read_exact(&mut rest).await.map_err(io)?;
        Ok(())
    }
}

/// Loopback, private, link-local and other non-public ranges.
pub fn is_internal(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_broadcast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(ip) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_internal_addresses() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "0.0.0.0",
        ] {
            assert!(is_internal(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "100.128.0.1", "2606:4700::1111"] {
            assert!(!is_internal(ip.parse().unwrap()), "{ip}");
        }
    }
}
