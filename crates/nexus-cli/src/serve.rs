use std::{fs::File, path::Path, time::Duration};

use nexus_controller::Server;
use nexus_core::{
    config::Config,
    db::{Db, MigrationPolicy},
    logging, Error, Result,
};

pub async fn run(data_dir: &Path, open: bool) -> Result<()> {
    let config = Config::load(data_dir)?;
    let lock = File::create(data_dir.join("nexus.lock"))?;
    if lock.try_lock().is_err() {
        return already_running(&config, open).await;
    }
    let logs = logging::init(data_dir, &config.logging.level)?;
    let db = Db::open(&data_dir.join("nexus.db"), MigrationPolicy::RequireApproval)?;
    let base = address(&config);
    let server = Server::new(config, db, logs)?;
    // The code is in the fragment, which browsers never send over the network.
    let url = match server.setup_token() {
        Some(token) => {
            println!("\n  First start. Setup code: {token}");
            format!("{base}/#setup={token}")
        }
        None => base,
    };
    println!("\n  NEXUS OS is running: {url}\n  Press Ctrl+C to stop. Open browsers are closed as well.\n");
    if open {
        open_dashboard(&url);
    }
    server.run(shutdown_signal()).await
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

async fn already_running(config: &Config, open: bool) -> Result<()> {
    let base = address(config);
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build();
    let answers = match client {
        Ok(client) => client.get(format!("{base}/api/status")).send().await.is_ok_and(|r| r.status().is_success()),
        Err(_) => false,
    };
    if open && (answers || config.tls().is_some()) {
        println!("NEXUS OS is already running: {base}");
        open_dashboard(&base);
        return Ok(());
    }
    Err(Error::conflict("another NEXUS process is using this data folder"))
}

fn open_dashboard(url: &str) {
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
    if command.arg(url).stdout(silent()).stderr(silent()).spawn().is_err() {
        println!("  Open the address above in your browser.");
    }
}

async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            },
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(windows)]
    {
        use tokio::signal::windows::{ctrl_close, ctrl_shutdown};
        // Closing the console window counts as a request to stop, too.
        match (ctrl_close(), ctrl_shutdown()) {
            (Ok(mut close), Ok(mut shutdown)) => tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = close.recv() => {}
                _ = shutdown.recv() => {}
            },
            _ => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
}
