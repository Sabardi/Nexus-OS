//! The listener: accepts clients, enforces limits and moves bytes.

use std::{
    net::SocketAddr,
    sync::{
        atomic::{AtomicU64, Ordering::Relaxed},
        Arc, Mutex, PoisonError,
    },
    time::{Duration, Instant},
};

use nexus_core::{secrets::Sensitive, store::proxies::Protocol, Error, Result};
use serde::Serialize;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpListener,
    sync::Semaphore,
    time::timeout,
};
use tokio_rustls::TlsAcceptor;
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use super::{
    dial::{Credentials, DialError, HttpForm, Route},
    handshake::{http_reply, read_http, read_socks5, socks5_reply, Failure, Request},
    tls::{self, Stream},
};

const HANDSHAKE_LIMIT: Duration = Duration::from_secs(15);

/// Which client protocol a listener speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accept {
    Http,
    Socks5,
}

impl From<Protocol> for Accept {
    fn from(protocol: Protocol) -> Self {
        match protocol {
            Protocol::Http => Self::Http,
            Protocol::Socks5 => Self::Socks5,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProxyOptions {
    pub name: String,
    pub listen: SocketAddr,
    pub accept: Accept,
    pub auth: Option<Credentials>,
    /// Certificate and key, if clients must connect with TLS.
    pub tls: Option<Sensitive>,
    pub route: Route,
    pub max_connections: usize,
    pub connect_timeout: Duration,
    pub idle_timeout: Duration,
}

#[derive(Default)]
struct Stats {
    active: AtomicU64,
    total: AtomicU64,
    failed: AtomicU64,
    rejected: AtomicU64,
    bytes_up: AtomicU64,
    bytes_down: AtomicU64,
    last_error: Mutex<Option<String>>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct StatsSnapshot {
    pub active: u64,
    pub total: u64,
    pub failed: u64,
    pub rejected: u64,
    pub bytes_up: u64,
    pub bytes_down: u64,
    pub last_error: Option<String>,
}

impl Stats {
    fn fail(&self, name: &str, message: &str) {
        self.failed.fetch_add(1, Relaxed);
        let mut last = self.last_error.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_deref() != Some(message) {
            tracing::warn!(target: "nexus_proxy", "[{name}] {message}");
            *last = Some(message.to_owned());
        }
    }
}

struct ActiveGuard<'a>(&'a Stats);

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Relaxed);
    }
}

/// A running listener. Dropping the handle closes it and all its connections.
pub struct ProxyHandle {
    address: SocketAddr,
    stats: Arc<Stats>,
    cancel: CancellationToken,
    tasks: TaskTracker,
}

impl ProxyHandle {
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn stats(&self) -> StatsSnapshot {
        let stats = &self.stats;
        StatsSnapshot {
            active: stats.active.load(Relaxed),
            total: stats.total.load(Relaxed),
            failed: stats.failed.load(Relaxed),
            rejected: stats.rejected.load(Relaxed),
            bytes_up: stats.bytes_up.load(Relaxed),
            bytes_down: stats.bytes_down.load(Relaxed),
            last_error: stats.last_error.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        }
    }

    pub async fn stop(self) {
        self.cancel.cancel();
        self.tasks.wait().await;
    }
}

impl Drop for ProxyHandle {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub async fn start(options: ProxyOptions) -> Result<ProxyHandle> {
    let acceptor = options.tls.as_ref().map(tls::acceptor).transpose()?;
    let listener = TcpListener::bind(options.listen)
        .await
        .map_err(|e| Error::conflict(format!("cannot listen on {}: {e}", options.listen)))?;
    let address = listener.local_addr()?;
    let stats = Arc::new(Stats::default());
    let cancel = CancellationToken::new();
    let tasks = TaskTracker::new();
    tracing::info!(target: "nexus_proxy", "[{}] listening on {address}", options.name);
    tasks.spawn(accept_loop(listener, acceptor, Arc::new(options), stats.clone(), cancel.clone(), tasks.clone()));
    tasks.close();
    Ok(ProxyHandle { address, stats, cancel, tasks })
}

async fn accept_loop(
    listener: TcpListener,
    acceptor: Option<TlsAcceptor>,
    options: Arc<ProxyOptions>,
    stats: Arc<Stats>,
    cancel: CancellationToken,
    tasks: TaskTracker,
) {
    let slots = Arc::new(Semaphore::new(options.max_connections));
    loop {
        let accepted = tokio::select! {
            () = cancel.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        let client = match accepted {
            Ok((client, _)) => client,
            Err(error) => {
                // For example, too many open files. Pause instead of spinning.
                stats.fail(&options.name, &format!("cannot accept connections: {error}"));
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
        };
        stats.total.fetch_add(1, Relaxed);
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            stats.rejected.fetch_add(1, Relaxed);
            continue;
        };
        let _ = client.set_nodelay(true);
        let acceptor = acceptor.clone();
        let (options, stats, cancel) = (options.clone(), stats.clone(), cancel.clone());
        tasks.spawn(async move {
            let _slot = slot;
            stats.active.fetch_add(1, Relaxed);
            let _active = ActiveGuard(&stats);
            let work = async {
                let client: Stream = match acceptor {
                    // Strangers that do not speak TLS are dropped without an answer.
                    Some(acceptor) => match timeout(HANDSHAKE_LIMIT, acceptor.accept(client)).await {
                        Ok(Ok(client)) => Box::new(client),
                        _ => {
                            stats.rejected.fetch_add(1, Relaxed);
                            return;
                        }
                    },
                    None => Box::new(client),
                };
                serve(client, &options, &stats).await;
            };
            tokio::select! {
                () = cancel.cancelled() => {}
                () = work => {}
            }
        });
    }
    tracing::info!(target: "nexus_proxy", "[{}] stopped", options.name);
}

async fn serve(mut client: Stream, options: &ProxyOptions, stats: &Stats) {
    let auth = options.auth.as_ref();
    let request = timeout(HANDSHAKE_LIMIT, async {
        match options.accept {
            Accept::Http => read_http(&mut client, auth).await,
            Accept::Socks5 => read_socks5(&mut client, auth).await,
        }
    })
    .await;
    let request = match request {
        Ok(Ok(request)) => request,
        Err(_) | Ok(Err(Failure::Drop)) => return,
        Ok(Err(Failure::Unauthorized)) => {
            stats.rejected.fetch_add(1, Relaxed);
            if options.accept == Accept::Http {
                let extra = "Proxy-Authenticate: Basic realm=\"NEXUS\"\r\n";
                finish(&mut client, "407 Proxy Authentication Required", extra, "Authentication required").await;
            }
            return;
        }
        Ok(Err(Failure::Refused(reason))) => {
            stats.rejected.fetch_add(1, Relaxed);
            if options.accept == Accept::Http {
                finish(&mut client, "400 Bad Request", "", reason).await;
            }
            return;
        }
    };
    if let Err((error, socks)) = relay(&mut client, request, options, stats).await {
        stats.fail(&options.name, &error.to_string());
        if socks {
            let code = match error {
                DialError::Proxy(_) => 1,
                DialError::Blocked(_) => 2,
                DialError::Destination(_) => 4,
            };
            let _ = socks5_reply(&mut client, code).await;
        } else {
            let status = if matches!(error, DialError::Blocked(_)) { "403 Forbidden" } else { "502 Bad Gateway" };
            finish(&mut client, status, "", &format!("NEXUS blocked this connection: {error}")).await;
        }
    }
}

/// Answer and close. Pending input is drained briefly, because closing with
/// unread data would reset the connection before the client sees the answer.
async fn finish(client: &mut Stream, status: &str, extra: &str, body: &str) {
    if http_reply(client, status, extra, body).await.is_ok() && client.shutdown().await.is_ok() {
        let mut sink = [0; 4096];
        let _ =
            timeout(Duration::from_secs(1), async { while client.read(&mut sink).await.is_ok_and(|n| n > 0) {} }).await;
    }
}

async fn relay(
    client: &mut Stream,
    request: Request,
    options: &ProxyOptions,
    stats: &Stats,
) -> std::result::Result<(), (DialError, bool)> {
    let limit = options.connect_timeout;
    let (mut server, first) = match request {
        Request::Tunnel { target, early, socks } => {
            let server = options.route.connect(&target, limit).await.map_err(|e| (e, socks))?;
            let reply = if socks {
                socks5_reply(client, 0).await
            } else {
                client.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").await
            };
            if reply.is_err() {
                return Ok(());
            }
            (server, early)
        }
        Request::Http { target, head, body } => {
            let (server, form) = options.route.connect_http(&target, limit).await.map_err(|e| (e, false))?;
            let mut first = match &form {
                HttpForm::Origin => head.render(None),
                HttpForm::Absolute(authorization) => head.render(Some((&target, authorization.as_deref()))),
            };
            first.extend(body);
            (server, first)
        }
    };
    if server.write_all(&first).await.is_err() {
        return Ok(());
    }
    stats.bytes_up.fetch_add(first.len() as u64, Relaxed);
    pipe(client, &mut server, options.idle_timeout, stats).await;
    Ok(())
}

/// Copy both ways until both sides finish or nothing moves for `idle`.
async fn pipe(client: &mut Stream, server: &mut Stream, idle: Duration, stats: &Stats) {
    let start = Instant::now();
    let last_ms = AtomicU64::new(0);
    let touch = || last_ms.store(start.elapsed().as_millis() as u64, Relaxed);
    let (client_read, client_write) = tokio::io::split(client);
    let (server_read, server_write) = tokio::io::split(server);
    let copy = async {
        tokio::join!(
            copy_one(client_read, server_write, &stats.bytes_up, touch),
            copy_one(server_read, client_write, &stats.bytes_down, touch),
        );
    };
    let watchdog = async {
        loop {
            let quiet = start.elapsed().saturating_sub(Duration::from_millis(last_ms.load(Relaxed)));
            match idle.checked_sub(quiet) {
                Some(left) if !left.is_zero() => tokio::time::sleep(left).await,
                _ => break,
            }
        }
    };
    tokio::select! {
        () = copy => {}
        () = watchdog => {}
    }
}

async fn copy_one(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    counter: &AtomicU64,
    touch: impl Fn(),
) {
    let mut buffer = vec![0; 16 * 1024];
    while let Ok(count @ 1..) = from.read(&mut buffer).await {
        touch();
        if to.write_all(&buffer[..count]).await.is_err() {
            break;
        }
        counter.fetch_add(count as u64, Relaxed);
    }
    let _ = to.shutdown().await;
}
