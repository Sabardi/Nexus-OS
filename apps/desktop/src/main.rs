//! The desktop app: starts the controller and shows its dashboard in a window.
//!
//! The window is an ordinary web page on 127.0.0.1. It has no access to Tauri
//! commands, so it can do exactly what the dashboard can do in a browser.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{path::PathBuf, sync::Mutex, time::Duration};

use nexus_controller::startup::{self, Ready, Startup};
use nexus_core::{
    config::{default_data_dir, Config},
    db::MigrationPolicy,
    Error, ErrorKind, Result,
};
use tauri::{
    async_runtime::{block_on, spawn, JoinHandle},
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
    webview::PageLoadEvent,
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tokio::sync::oneshot;

const WINDOW: &str = "main";
/// Closing browsers and proxies can take a moment.
const STOP_LIMIT: Duration = Duration::from_secs(20);

/// The controller running in this process, if this process started it.
struct Running {
    stop: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

struct Desktop {
    /// Address without the setup code, for reopening the window.
    url: String,
    running: Mutex<Option<Running>>,
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let handle = app.handle().clone();
            if let Err(error) = start(&handle) {
                message(&handle, &error.to_string(), MessageDialogKind::Error);
                handle.exit(1);
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            // Browsers and proxies keep running; the tray icon has "Quit".
            // A second copy of the app is only a window, so it really closes.
            if let WindowEvent::CloseRequested { api, .. } = event {
                if owns_controller(window.app_handle()) {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .build(tauri::generate_context!());
    match app {
        Ok(app) => app.run(|app, event| match event {
            RunEvent::Exit => stop(app),
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show(app),
            _ => {}
        }),
        Err(error) => {
            eprintln!("Error: {error}");
            std::process::exit(1);
        }
    }
}

fn start(app: &AppHandle) -> Result<()> {
    let data_dir = std::env::var_os("NEXUS_DATA_DIR").map_or_else(default_data_dir, |dir| Ok(PathBuf::from(dir)))?;
    startup::install_crypto()?;
    let startup = match block_on(startup::prepare(&data_dir, MigrationPolicy::RequireApproval)) {
        Err(error) if error.kind == ErrorKind::ApprovalRequired => {
            if !approve_migration(app) {
                return Err(Error::conflict("NEXUS OS was not started, because the database was not updated."));
            }
            block_on(startup::prepare(&data_dir, MigrationPolicy::Approved))?
        }
        other => other?,
    };
    let (url, running) = match startup {
        Startup::Ready(ready) => {
            let url = ready.url.clone();
            (url, Some(run(app.clone(), *ready)))
        }
        Startup::AlreadyRunning(url) => (url, None),
    };
    let owner = running.is_some();
    let home = url.split('#').next().unwrap_or(&url).to_owned();
    app.manage(Desktop { url: home, running: Mutex::new(running) });
    if owner {
        tray(app).map_err(|error| Error::internal(format!("the tray icon cannot be shown: {error}")))?;
    }
    if Config::load(&data_dir)?.tls().is_some() {
        // The window would refuse the private certificate; a browser lets the user decide.
        startup::open_in_browser(&url);
        if !owner {
            app.exit(0);
        }
        return Ok(());
    }
    open_window(app, &url)
}

fn owns_controller(app: &AppHandle) -> bool {
    app.try_state::<Desktop>().is_some_and(|desktop| desktop.running.lock().is_ok_and(|running| running.is_some()))
}

fn run(app: AppHandle, ready: Ready) -> Running {
    let (stop, stopped) = oneshot::channel::<()>();
    let task = spawn(async move {
        let _lock = ready.lock;
        let shutdown = async {
            let _ = stopped.await;
        };
        if let Err(error) = ready.server.run(shutdown).await {
            tracing::error!("the controller stopped: {error}");
            message(&app, &error.to_string(), MessageDialogKind::Error);
            app.exit(1);
        }
    });
    Running { stop, task }
}

/// Close browsers and proxies in order before the process ends.
fn stop(app: &AppHandle) {
    let running = app.try_state::<Desktop>().and_then(|desktop| desktop.running.lock().ok()?.take());
    if let Some(running) = running {
        let _ = running.stop.send(());
        if block_on(async { tokio::time::timeout(STOP_LIMIT, running.task).await }).is_err() {
            tracing::error!("the controller did not stop in time");
        }
    }
}

fn open_window(app: &AppHandle, url: &str) -> Result<()> {
    let url: Url = url.parse().map_err(|_| Error::internal("the dashboard address is invalid"))?;
    let origin = url.origin();
    WebviewWindowBuilder::new(app, WINDOW, WebviewUrl::External(url))
        .title("NEXUS OS")
        .inner_size(1280.0, 820.0)
        .min_inner_size(420.0, 480.0)
        // Exports are saved as files, which are blob: addresses of the same page.
        .on_navigation(move |target| target.origin() == origin || target.scheme() == "blob")
        .on_download(|_, _| true)
        .on_page_load(|_, page| {
            if page.event() == PageLoadEvent::Finished {
                tracing::info!("dashboard window ready");
            }
        })
        .build()
        .map(|_| ())
        .map_err(|error| Error::internal(format!("the window cannot be opened: {error}")))
}

fn show(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    } else if let Some(desktop) = app.try_state::<Desktop>() {
        startup::open_in_browser(&desktop.url);
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open NEXUS OS", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit (closes browsers and proxies)", true, None::<&str>)?;
    let mut tray = TrayIconBuilder::new().tooltip("NEXUS OS").menu(&Menu::with_items(app, &[&open, &quit])?);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, event| match event.id().as_ref() {
        "open" => show(app),
        "quit" => app.exit(0),
        _ => {}
    })
    .build(app)?;
    Ok(())
}

fn approve_migration(app: &AppHandle) -> bool {
    app.dialog()
        .message("This version needs to update its database. A backup copy is made first. Update now?")
        .title("NEXUS OS")
        .buttons(MessageDialogButtons::OkCancelCustom("Update".into(), "Quit".into()))
        .blocking_show()
}

fn message(app: &AppHandle, text: &str, kind: MessageDialogKind) {
    app.dialog().message(text).title("NEXUS OS").kind(kind).blocking_show();
}
