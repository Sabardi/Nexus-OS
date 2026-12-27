//! Starting a controller on this computer, shared by the `nexus` command and
//! the desktop app.

use std::{fs::File, path::Path, time::Duration};

use nexus_core::{
    config::{create_private_dir, Config},
    db::{Db, MigrationPolicy},
    logging, Error, Result,
};

use crate::Server;

pub enum Startup {
    Ready(Box<Ready>),
    /// Another process already serves this data folder at the given address.
    AlreadyRunning(String),
}

pub struct Ready {
    pub server: Server,
    /// Address of the dashboard. Contains the setup code at the first start.
    pub url: String,
    /// Keeps other processes away from the data folder while it is held.
    pub lock: File,
}

// Browsers and proxies in use today do not require post-quantum key exchange,
// and `ring` builds on every target without extra tools.
#[allow(deprecated)]
pub fn install_crypto() -> Result<()> {
    rustls::crypto::ring::default_provider()
        .install_default()
        .map_err(|_| Error::internal("TLS is already initialised"))
}

pub async fn prepare(data_dir: &Path, migrations: MigrationPolicy) -> Result<Startup> {
    create_private_dir(data_dir)?;
    let config = Config::load(data_dir)?;
    let base = address(&config);
    let lock = File::create(data_dir.join("nexus.lock"))?;
    if lock.try_lock().is_err() {
        if config.tls().is_some() || answers(&base).await {
            return Ok(Startup::AlreadyRunning(base));
        }
        return Err(Error::conflict("another NEXUS process is using this data folder"));
    }
    // Before logging starts, because the desktop app calls again after asking the user.
    let db = Db::open(&data_dir.join("nexus.db"), migrations)?;
    let logs = logging::init(data_dir, &config.logging.level)?;
    let server = Server::new(config, db, logs)?;
    // The code is in the fragment, which browsers never send over the network.
    let url = match server.setup_token() {
        Some(token) => format!("{base}/#setup={token}"),
        None => base,
    };
    Ok(Startup::Ready(Box::new(Ready { server, url, lock })))
}

fn address(config: &Config) -> String {
    let scheme = if config.tls().is_some() { "https" } else { "http" };
    let host = config.server.host;
    let host = match host {
        ip if ip.is_unspecified() => "localhost".into(),
        std::net::IpAddr::V6(ip) => format!("[{ip}]"),
        ip => ip.to_string(),
    };
    format!("{scheme}://{host}:{}", config.server.port)
}

async fn answers(base: &str) -> bool {
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build();
    match client {
        Ok(client) => client.get(format!("{base}/api/status")).send().await.is_ok_and(|r| r.status().is_success()),
        Err(_) => false,
    }
}

/// Open the dashboard in the user's own browser. False if that is not possible.
pub fn open_in_browser(url: &str) -> bool {
    let mut command = if cfg!(windows) {
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut command = std::process::Command::new(Path::new(&root).join(r"System32\rundll32.exe"));
        command.arg("url.dll,FileProtocolHandler");
        command
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    let silent = std::process::Stdio::null;
    command.arg(url).stdout(silent()).stderr(silent()).spawn().is_ok()
}
