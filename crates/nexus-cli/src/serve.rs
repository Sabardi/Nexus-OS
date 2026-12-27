use std::path::Path;

use nexus_controller::startup::{self, Startup};
use nexus_core::{db::MigrationPolicy, Error, Result};

pub async fn run(data_dir: &Path, open: bool) -> Result<()> {
    match startup::prepare(data_dir, MigrationPolicy::RequireApproval).await? {
        Startup::Ready(ready) => {
            if let Some(token) = ready.server.setup_token() {
                println!("\n  First start. Setup code: {token}");
            }
            println!(
                "\n  NEXUS OS is running: {}\n  Press Ctrl+C to stop. Open browsers are closed as well.\n",
                ready.url
            );
            if open {
                open_dashboard(&ready.url);
            }
            ready.server.run(shutdown_signal()).await
        }
        Startup::AlreadyRunning(url) if open => {
            println!("NEXUS OS is already running: {url}");
            open_dashboard(&url);
            Ok(())
        }
        Startup::AlreadyRunning(_) => Err(Error::conflict("another NEXUS process is using this data folder")),
    }
}

fn open_dashboard(url: &str) {
    if !startup::open_in_browser(url) {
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
