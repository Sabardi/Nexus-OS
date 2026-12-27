//! End-to-end tests of the proxy engine over real sockets.

use std::{net::SocketAddr, time::Duration};

use nexus_core::{secrets::Sensitive, store::proxies::Protocol};
use nexus_net::{
    discovery, egress,
    proxy::{start, Accept, Credentials, Direct, Identity, ProxyHandle, ProxyOptions, Route, Target, Upstream},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const LIMIT: Duration = Duration::from_secs(5);

/// Answers every HTTP request with the caller's address, like a public echo service.
async fn echo_service() -> SocketAddr {
    #[allow(deprecated)] // The ring provider is chosen on purpose, see the CLI.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, peer) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut request = vec![0; 4096];
                let _ = stream.read(&mut request).await;
                let ip = peer.ip().to_string();
                let answer =
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ip}", ip.len());
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    address
}

fn credentials() -> Credentials {
    Credentials { username: "user".into(), password: Sensitive::new("p@ss:word") }
}

fn direct() -> Route {
    Route::Direct(Direct { allow_private: true, ..Default::default() })
}

fn options(accept: Accept, auth: bool, route: Route) -> ProxyOptions {
    ProxyOptions {
        name: "test".into(),
        listen: "127.0.0.1:0".parse().unwrap(),
        accept,
        auth: auth.then(credentials),
        tls: None,
        route,
        max_connections: 32,
        connect_timeout: LIMIT,
        idle_timeout: LIMIT,
    }
}

fn upstream(handle: &ProxyHandle, protocol: Protocol, auth: bool) -> Upstream {
    Upstream {
        name: "up".into(),
        protocol,
        host: "127.0.0.1".into(),
        port: handle.address().port(),
        credentials: auth.then(credentials),
        tls_fingerprint: None,
    }
}

#[tokio::test]
async fn verifies_http_and_socks5_with_authentication() {
    let echo = format!("http://{}", echo_service().await);
    for (accept, protocol) in [(Accept::Http, Protocol::Http), (Accept::Socks5, Protocol::Socks5)] {
        let proxy = start(options(accept, true, direct())).await.unwrap();
        let report = egress::verify(&upstream(&proxy, protocol, true), &echo, Some("127.0.0.1")).await;
        assert!(report.ok, "{report:?}");
        assert_eq!(report.auth_enforced, Some(true));
        assert_eq!(report.same_as_direct, Some(true));
        assert!(proxy.stats().bytes_down > 0);

        let anonymous = upstream(&proxy, protocol, false);
        assert!(egress::preflight(&anonymous, &echo, LIMIT).await.is_err());
        let mut wrong = upstream(&proxy, protocol, true);
        wrong.credentials.as_mut().unwrap().password = Sensitive::new("nope");
        assert!(egress::preflight(&wrong, &echo, LIMIT).await.is_err());
        proxy.stop().await;
    }
}

#[tokio::test]
async fn encrypted_connection_accepts_only_the_known_server() {
    let echo = format!("http://{}", echo_service().await);
    let identity = Identity::generate().unwrap();
    let server = start(ProxyOptions { tls: Some(identity.pem.clone()), ..options(Accept::Http, true, direct()) }).await;
    let server = server.unwrap();
    let known = Upstream { tls_fingerprint: Some(identity.fingerprint), ..upstream(&server, Protocol::Http, true) };
    let report = egress::verify(&known, &echo, None).await;
    assert!(report.ok, "{report:?}");
    assert_eq!(report.auth_enforced, Some(true));
    egress::preflight(&known, &echo, LIMIT).await.unwrap();

    let stranger = Identity::generate().unwrap().fingerprint;
    let impostor = Upstream { tls_fingerprint: Some(stranger), ..known.clone() };
    assert!(egress::preflight(&impostor, &echo, LIMIT).await.unwrap_err().contains("could not prove"));
    let plain = Upstream { tls_fingerprint: None, ..known };
    assert!(egress::preflight(&plain, &echo, LIMIT).await.is_err());
}

#[tokio::test]
async fn reports_a_wrong_egress_address() {
    let echo = format!("http://{}", echo_service().await);
    let proxy = start(options(Accept::Http, false, direct())).await.unwrap();
    let report = egress::verify(&upstream(&proxy, Protocol::Http, false), &echo, Some("203.0.113.9")).await;
    assert!(!report.ok);
    assert_eq!(report.matches_expected, Some(false));
}

#[tokio::test]
#[cfg(target_os = "linux")] // Other systems do not answer on all of 127.0.0.0/8 by default.
async fn egress_address_follows_the_bind_address() {
    let echo = format!("http://{}", echo_service().await);
    let route =
        Route::Direct(Direct { bind: Some("127.0.0.2".parse().unwrap()), allow_private: true, ..Default::default() });
    let proxy = start(options(Accept::Http, false, route)).await.unwrap();
    let report = egress::verify(&upstream(&proxy, Protocol::Http, false), &echo, Some("127.0.0.2")).await;
    assert!(report.ok, "{report:?}");
    assert_eq!(report.same_as_direct, Some(false));
}

/// Browser -> gateway -> authenticated proxy, in every protocol combination,
/// for tunnels and for plain HTTP.
#[tokio::test]
async fn gateway_chains_to_an_authenticated_upstream() {
    let echo = echo_service().await;
    for (accept, protocol) in [(Accept::Http, Protocol::Http), (Accept::Socks5, Protocol::Socks5)] {
        let exit = start(options(accept, true, direct())).await.unwrap();
        let route = Route::Upstreams(vec![upstream(&exit, protocol, true)]);
        let gateway = start(options(Accept::Http, false, route)).await.unwrap();

        let tunnel = upstream(&gateway, Protocol::Http, false);
        let target = Target { host: "localhost".into(), port: echo.port() };
        let mut stream = tunnel.connect(&target, LIMIT).await.unwrap();
        stream.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        assert!(answer.ends_with("127.0.0.1"), "{answer}");

        let report = egress::verify(&tunnel, &format!("http://{echo}"), None).await;
        assert!(report.ok, "{report:?}");
        assert!(exit.stats().total >= 2);
    }
}

#[tokio::test]
async fn fails_closed_and_uses_only_approved_failover() {
    let echo = format!("http://{}", echo_service().await);
    let dead = {
        let proxy = start(options(Accept::Http, false, direct())).await.unwrap();
        let dead = upstream(&proxy, Protocol::Http, false);
        proxy.stop().await;
        dead
    };
    let gateway = start(options(Accept::Http, false, Route::Upstreams(vec![dead.clone()]))).await.unwrap();
    let report = egress::verify(&upstream(&gateway, Protocol::Http, false), &echo, None).await;
    assert_eq!(report.egress_ip, None, "traffic must not fall back to a direct connection");
    assert!(gateway.stats().last_error.unwrap().contains("unreachable"));

    let backup = start(options(Accept::Socks5, true, direct())).await.unwrap();
    let route = Route::Upstreams(vec![dead, upstream(&backup, Protocol::Socks5, true)]);
    let gateway = start(options(Accept::Http, false, route)).await.unwrap();
    let report = egress::verify(&upstream(&gateway, Protocol::Http, false), &echo, None).await;
    assert!(report.ok, "{report:?}");
    assert!(backup.stats().total > 0);
}

#[tokio::test]
async fn blocks_private_and_own_addresses() {
    let echo = format!("http://{}", echo_service().await);
    let proxy = start(options(Accept::Http, false, Route::Direct(Direct::default()))).await.unwrap();
    let report = egress::verify(&upstream(&proxy, Protocol::Http, false), &echo, None).await;
    assert!(!report.ok);
    assert!(proxy.stats().last_error.unwrap().contains("management"));
}

#[tokio::test]
async fn enforces_connection_limit_and_idle_timeout() {
    let echo = echo_service().await;
    let mut limited = options(Accept::Http, false, direct());
    limited.max_connections = 1;
    limited.idle_timeout = Duration::from_millis(300);
    let proxy = start(limited).await.unwrap();
    let up = upstream(&proxy, Protocol::Http, false);
    let target = Target { host: "127.0.0.1".into(), port: echo.port() };
    let mut first = up.connect(&target, LIMIT).await.unwrap();
    assert!(up.connect(&target, LIMIT).await.is_err());
    assert_eq!(proxy.stats().rejected, 1);
    // Nothing is sent, so the idle timeout closes the tunnel and frees the slot.
    assert_eq!(first.read(&mut [0; 8]).await.unwrap_or(0), 0);
    up.connect(&target, LIMIT).await.unwrap();
}

#[tokio::test]
async fn malformed_input_is_dropped() {
    let proxy = start(options(Accept::Socks5, false, direct())).await.unwrap();
    for garbage in [&b"GET / HTTP/1.1\r\n\r\n"[..], &[5, 1, 0, 5, 9, 0, 1][..], &[0; 64][..]] {
        let mut stream = TcpStream::connect(proxy.address()).await.unwrap();
        stream.write_all(garbage).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut sink = Vec::new();
        let _ = tokio::time::timeout(LIMIT, stream.read_to_end(&mut sink)).await.expect("must close");
    }
    let mut stats = proxy.stats();
    for _ in 0..50 {
        if stats.active == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        stats = proxy.stats();
    }
    assert_eq!(stats.active, 0);
}

/// RDP safety: running, failing and stopping proxies leaves the management network untouched.
#[tokio::test]
async fn management_network_is_unchanged_by_proxy_lifecycle() {
    let before = discovery::inspect().baseline();
    // Without this, a script that fails on Windows would make the comparison meaningless.
    #[cfg(windows)]
    assert_eq!(before.unreadable, Vec::<String>::new());
    let echo = format!("http://{}", echo_service().await);
    let proxy = start(options(Accept::Http, false, direct())).await.unwrap();
    egress::verify(&upstream(&proxy, Protocol::Http, false), &echo, None).await;
    let running = discovery::inspect().baseline();
    proxy.stop().await;
    let after = discovery::inspect().baseline();
    assert_eq!(before.compare(&running).changes, vec![]);
    assert_eq!(before.compare(&after).changes, vec![]);
}
