//! The NEXUS controller: one process that serves the dashboard and API and
//! supervises browsers, proxies, automation and nodes.

mod api;
mod services;
pub mod startup;

use std::{future::Future, net::TcpListener, sync::Arc, time::Duration};

use nexus_core::{config::Config, db::Db, logging::LogBuffer, Error, Result};

pub use services::App;

/// A controller that is listening. Await [`Server::run`] to serve requests.
pub struct Server {
    app: Arc<App>,
    listener: TcpListener,
}

impl Server {
    pub fn new(config: Config, db: Db, logs: LogBuffer) -> Result<Self> {
        let address = (config.server.host, config.server.port);
        let listener = TcpListener::bind(address)
            .map_err(|e| Error::conflict(format!("cannot listen on {}:{}: {e}", address.0, address.1)))?;
        listener.set_nonblocking(true)?;
        Ok(Self { app: App::new(config, db, logs)?, listener })
    }

    pub fn port(&self) -> Result<u16> {
        Ok(self.listener.local_addr()?.port())
    }

    /// One-time token that allows creating the first account.
    pub fn setup_token(&self) -> Option<String> {
        self.app.setup_token()
    }

    /// Serve until `shutdown` resolves, then close browsers and proxies in order.
    pub async fn run(self, shutdown: impl Future<Output = ()> + Send + 'static) -> Result<()> {
        let app = self.app;
        app.start_background().await;
        let handle = axum_server::Handle::new();
        tokio::spawn({
            let (handle, app) = (handle.clone(), app.clone());
            async move {
                shutdown.await;
                tracing::info!("shutting down");
                app.stop_all().await;
                handle.graceful_shutdown(Some(Duration::from_secs(3)));
            }
        });
        let router = api::router(app.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>();
        let tls = app.config.tls().map(|(cert, key)| (cert.to_owned(), key.to_owned()));
        let served = match tls {
            Some((cert, key)) => {
                let tls = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
                    .await
                    .map_err(|e| Error::invalid(format!("the TLS certificate or key cannot be used: {e}")))?;
                axum_server::from_tcp_rustls(self.listener, tls)?.handle(handle).serve(router).await
            }
            None => axum_server::from_tcp(self.listener)?.handle(handle).serve(router).await,
        };
        served.map_err(Error::from)
    }
}
