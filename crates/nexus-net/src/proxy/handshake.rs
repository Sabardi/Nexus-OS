//! Parsing of client requests.

use std::net::{Ipv4Addr, Ipv6Addr};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::dial::{Credentials, Target};

const MAX_HEAD: usize = 32 * 1024;

pub enum Request {
    /// Open a tunnel. `early` was already received and belongs to it.
    Tunnel { target: Target, early: Vec<u8>, socks: bool },
    /// Forward one plain HTTP request.
    Http { target: Target, head: HttpHead, body: Vec<u8> },
}

pub struct HttpHead {
    method: String,
    path: String,
    version: String,
    headers: Vec<String>,
}

impl HttpHead {
    /// Serialize without hop-by-hop headers. The connection is closed after one
    /// exchange, so that a later request cannot slip through to the same server.
    pub fn render(&self, absolute_for: Option<(&Target, Option<&str>)>) -> Vec<u8> {
        let uri = match absolute_for {
            Some((target, _)) => format!("http://{target}{}", self.path),
            None => self.path.clone(),
        };
        let mut text = format!("{} {uri} {}\r\n", self.method, self.version);
        for header in &self.headers {
            let name = header.split(':').next().unwrap_or_default().trim().to_ascii_lowercase();
            if !matches!(name.as_str(), "connection" | "proxy-connection" | "proxy-authorization" | "keep-alive") {
                text.push_str(header);
                text.push_str("\r\n");
            }
        }
        if let Some((_, Some(authorization))) = absolute_for {
            text.push_str(&format!("Proxy-Authorization: {authorization}\r\n"));
        }
        text.push_str("Connection: close\r\n\r\n");
        text.into_bytes()
    }
}

pub enum Failure {
    /// Closed or malformed; there is nobody to answer.
    Drop,
    Unauthorized,
    /// Understood, but not allowed or supported.
    Refused(&'static str),
}

impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self::Drop
    }
}

fn same(a: &[u8], b: &[u8]) -> bool {
    // Comparing digests keeps the timing independent of the secret.
    Sha256::digest(a) == Sha256::digest(b)
}

pub async fn read_socks5(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    auth: Option<&Credentials>,
) -> Result<Request, Failure> {
    if stream.read_u8().await? != 5 {
        return Err(Failure::Drop);
    }
    let mut methods = vec![0; stream.read_u8().await? as usize];
    stream.read_exact(&mut methods).await?;
    let method = if auth.is_some() { 2 } else { 0 };
    if !methods.contains(&method) {
        stream.write_all(&[5, 0xff]).await?;
        return Err(Failure::Unauthorized);
    }
    stream.write_all(&[5, method]).await?;
    if let Some(expected) = auth {
        if stream.read_u8().await? != 1 {
            return Err(Failure::Drop);
        }
        let mut username = vec![0; stream.read_u8().await? as usize];
        stream.read_exact(&mut username).await?;
        let mut password = vec![0; stream.read_u8().await? as usize];
        stream.read_exact(&mut password).await?;
        let user_ok = same(&username, expected.username.as_bytes());
        let pass_ok = same(&password, expected.password.expose().as_bytes());
        if !(user_ok && pass_ok) {
            stream.write_all(&[1, 1]).await?;
            return Err(Failure::Unauthorized);
        }
        stream.write_all(&[1, 0]).await?;
    }
    let mut head = [0; 4];
    stream.read_exact(&mut head).await?;
    let host = match head[3] {
        1 => Ipv4Addr::from(stream.read_u32().await?).to_string(),
        4 => Ipv6Addr::from(stream.read_u128().await?).to_string(),
        3 => {
            let mut name = vec![0; stream.read_u8().await? as usize];
            stream.read_exact(&mut name).await?;
            String::from_utf8(name).map_err(|_| Failure::Drop)?
        }
        _ => return Err(Failure::Drop),
    };
    let port = stream.read_u16().await?;
    if head[0] != 5 || !valid_host(&host) {
        return Err(Failure::Drop);
    }
    if head[1] != 1 {
        socks5_reply(stream, 7).await?;
        return Err(Failure::Refused("only the SOCKS5 CONNECT command is supported"));
    }
    Ok(Request::Tunnel { target: Target { host, port }, early: Vec::new(), socks: true })
}

pub async fn socks5_reply(stream: &mut (impl AsyncRead + AsyncWrite + Unpin), code: u8) -> std::io::Result<()> {
    stream.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await
}

pub async fn http_reply(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    status: &str,
    extra: &str,
    body: &str,
) -> std::io::Result<()> {
    let text = format!(
        "HTTP/1.1 {status}\r\n{extra}Content-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(text.as_bytes()).await
}

pub async fn read_http(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    auth: Option<&Credentials>,
) -> Result<Request, Failure> {
    let mut buffer = Vec::with_capacity(2048);
    let end = loop {
        if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if buffer.len() > MAX_HEAD || stream.read_buf(&mut buffer).await? == 0 {
            return Err(Failure::Drop);
        }
    };
    let rest = buffer.split_off(end + 4);
    buffer.truncate(end);
    let text = String::from_utf8(buffer).map_err(|_| Failure::Drop)?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(uri), Some(version), None) = (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(Failure::Drop);
    };
    let headers: Vec<String> = lines.map(str::to_owned).collect();
    if let Some(expected) = auth {
        let sent = headers.iter().find_map(|header| {
            let (name, value) = header.split_once(':')?;
            name.trim().eq_ignore_ascii_case("proxy-authorization").then(|| value.trim().to_owned())
        });
        if !sent.is_some_and(|value| same(value.as_bytes(), expected.basic().as_bytes())) {
            return Err(Failure::Unauthorized);
        }
    }
    if method == "CONNECT" {
        let target = parse_authority(uri, None).ok_or(Failure::Refused("invalid CONNECT target"))?;
        return Ok(Request::Tunnel { target, early: rest, socks: false });
    }
    let without_scheme = uri
        .strip_prefix("http://")
        .ok_or(Failure::Refused("send requests to this proxy with an absolute http:// address"))?;
    let split = without_scheme.find(['/', '?']).unwrap_or(without_scheme.len());
    let (authority, path) = without_scheme.split_at(split);
    let target = parse_authority(authority, Some(80)).ok_or(Failure::Refused("invalid address"))?;
    let path = if path.starts_with('/') { path.to_owned() } else { format!("/{path}") };
    let head = HttpHead { method: method.into(), path, version: version.into(), headers };
    Ok(Request::Http { target, head, body: rest })
}

fn valid_host(host: &str) -> bool {
    !host.is_empty() && host.len() <= 253 && host.chars().all(|c| c.is_ascii_alphanumeric() || ".-_:".contains(c))
}

fn parse_authority(text: &str, default_port: Option<u16>) -> Option<Target> {
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, tail) = rest.split_once(']')?;
        (host, tail.strip_prefix(':'))
    } else {
        text.split_once(':').map_or((text, None), |(host, port)| (host, Some(port)))
    };
    let port = match port {
        Some(port) => port.parse().ok()?,
        None => default_port?,
    };
    valid_host(host).then(|| Target { host: host.to_owned(), port })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_authorities() {
        let parse = |t| parse_authority(t, Some(80)).map(|t| (t.host, t.port));
        assert_eq!(parse("example.com"), Some(("example.com".into(), 80)));
        assert_eq!(parse("example.com:8080"), Some(("example.com".into(), 8080)));
        assert_eq!(parse("[2001:db8::1]:443"), Some(("2001:db8::1".into(), 443)));
        for bad in ["", "a:b", "user@host", "a:99999", "[::1"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(parse_authority("example.com", None), None);
    }

    #[test]
    fn strips_proxy_headers() {
        let head = HttpHead {
            method: "GET".into(),
            path: "/x".into(),
            version: "HTTP/1.1".into(),
            headers: vec!["Host: a".into(), "Proxy-Authorization: Basic zzz".into(), "Connection: keep-alive".into()],
        };
        let text = String::from_utf8(head.render(None)).unwrap();
        assert_eq!(text, "GET /x HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n");
        let target = Target { host: "a".into(), port: 80 };
        let text = String::from_utf8(head.render(Some((&target, Some("Basic up"))))).unwrap();
        assert!(text.starts_with("GET http://a:80/x HTTP/1.1\r\n"));
        assert!(text.contains("Proxy-Authorization: Basic up\r\n") && !text.contains("zzz"));
    }
}
