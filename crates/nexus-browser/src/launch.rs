//! Starting and stopping an isolated browser process.

use std::{
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use nexus_core::{
    config::create_private_dir,
    store::profiles::{ProfileSettings, WebRtcPolicy},
    Error, ErrorKind, Result,
};
use serde_json::{json, Value};
use tokio::{
    process::{Child, Command},
    sync::{oneshot, watch},
};

use crate::{Browser, BrowserKind};

const STOP_GRACE: Duration = Duration::from_secs(10);
const DEVTOOLS_WAIT: Duration = Duration::from_secs(30);

pub struct LaunchSpec<'a> {
    pub browser: &'a Browser,
    pub data_dir: &'a Path,
    pub downloads_dir: &'a Path,
    pub settings: &'a ProfileSettings,
    /// The profile's local gateway. `None` means an explicitly direct profile.
    pub gateway: Option<SocketAddr>,
    /// Open a loopback automation port. Off for normal browsing.
    pub automation: bool,
    pub headless: bool,
}

/// A browser that is supervised until it exits.
pub struct RunningBrowser {
    pub pid: u32,
    pub kind: BrowserKind,
    /// DevTools address, only for automation launches.
    pub devtools: Option<String>,
    stop: Option<oneshot::Sender<()>>,
    exited: watch::Receiver<bool>,
}

impl RunningBrowser {
    /// Resolves once the process has ended, for whatever reason.
    pub fn exited(&self) -> watch::Receiver<bool> {
        self.exited.clone()
    }

    /// Ask the browser to close normally, so that it saves its data. It is
    /// ended by force if that takes too long.
    pub async fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        let _ = self.exited.wait_for(|done| *done).await;
    }
}

pub async fn launch(spec: LaunchSpec<'_>) -> Result<RunningBrowser> {
    create_private_dir(spec.data_dir)?;
    create_private_dir(spec.downloads_dir)?;
    let kind = spec.browser.kind;
    if spec.automation && !kind.is_chromium() {
        return Err(Error::new(ErrorKind::Unsupported, "automation needs Chrome, Edge, Chromium or Brave"));
    }
    let arguments = if kind.is_chromium() {
        write_chromium_preferences(&spec)?;
        chromium_arguments(&spec)
    } else {
        std::fs::write(spec.data_dir.join("user.js"), firefox_preferences(&spec))?;
        firefox_arguments(&spec)
    };
    let port_file = spec.data_dir.join("DevToolsActivePort");
    if spec.automation && port_file.exists() {
        std::fs::remove_file(&port_file)?;
    }
    let mut command = Command::new(&spec.browser.path);
    command.args(arguments).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if !cfg!(windows) && !spec.settings.timezone.is_empty() {
        command.env("TZ", &spec.settings.timezone);
    }
    let mut child = command.spawn().map_err(|e| Error::internal(format!("the browser could not be started: {e}")))?;
    let pid = child.id().ok_or_else(|| Error::internal("the browser closed immediately"))?;
    let devtools = if spec.automation {
        match wait_for_devtools(&mut child, &port_file).await {
            Ok(address) => Some(address),
            Err(error) => {
                terminate(&mut child, pid).await;
                return Err(error);
            }
        }
    } else {
        None
    };
    let (stop, stop_requested) = oneshot::channel();
    let (exit, exited) = watch::channel(false);
    tokio::spawn(async move {
        tokio::select! {
            _ = child.wait() => {}
            // A dropped handle also ends the browser: nothing would supervise it.
            _ = stop_requested => terminate(&mut child, pid).await,
        }
        let _ = exit.send(true);
    });
    Ok(RunningBrowser { pid, kind, devtools, stop: Some(stop), exited })
}

async fn terminate(child: &mut Child, pid: u32) {
    request_close(pid).await;
    if tokio::time::timeout(STOP_GRACE, child.wait()).await.is_err() {
        tracing::warn!("browser {pid} did not close in time and was ended");
        let _ = child.kill().await;
    }
}

#[cfg(unix)]
async fn request_close(pid: u32) {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, Signal, System};
    let pid = Pid::from_u32(pid);
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing());
    if let Some(process) = system.process(pid) {
        process.kill_with(Signal::Term);
    }
}

#[cfg(windows)]
async fn request_close(pid: u32) {
    // Without /F this posts a close message to the browser's windows.
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let _ = Command::new(PathBuf::from(root).join(r"System32\taskkill.exe"))
        .args(["/PID", &pid.to_string(), "/T"])
        .creation_flags(0x0800_0000)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await;
}

async fn wait_for_devtools(child: &mut Child, port_file: &PathBuf) -> Result<String> {
    let deadline = tokio::time::Instant::now() + DEVTOOLS_WAIT;
    while tokio::time::Instant::now() < deadline {
        if child.try_wait()?.is_some() {
            return Err(Error::conflict("the browser closed right after starting; is this profile already open?"));
        }
        if let Ok(text) = std::fs::read_to_string(port_file) {
            if let Some((port, path)) = text.trim().split_once('\n') {
                return Ok(format!("ws://127.0.0.1:{}{}", port.trim(), path.trim()));
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(Error::internal("the browser did not become ready for automation"))
}

fn chromium_arguments(spec: &LaunchSpec) -> Vec<String> {
    let settings = spec.settings;
    let mut args = vec![
        format!("--user-data-dir={}", spec.data_dir.display()),
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        format!("--window-size={},{}", settings.window_width, settings.window_height),
    ];
    if !settings.language.is_empty() {
        args.push(format!("--lang={}", settings.language));
        args.push(format!("--accept-lang={}", accept_languages(&settings.language, ",")));
    }
    if !settings.user_agent.is_empty() {
        args.push(format!("--user-agent={}", settings.user_agent));
    }
    if let Some(gateway) = spec.gateway {
        args.push(format!("--proxy-server=http://{gateway}"));
        args.push("--disable-quic".into());
    }
    if settings.webrtc == WebRtcPolicy::ProxyOnly {
        args.push("--webrtc-ip-handling-policy=disable_non_proxied_udp".into());
        args.push("--force-webrtc-ip-handling-policy=disable_non_proxied_udp".into());
    }
    if spec.automation {
        // Port 0 picks a free port; Chromium binds it to loopback only.
        args.push("--remote-debugging-port=0".into());
    }
    if spec.headless {
        args.push("--headless=new".into());
    }
    if spec.automation {
        args.push("about:blank".into());
    } else if !settings.start_url.is_empty() {
        args.push(settings.start_url.clone());
    }
    args
}

/// `id-ID` becomes `id-ID,id`.
fn accept_languages(tag: &str, separator: &str) -> String {
    match tag.split_once('-') {
        Some((base, _)) => format!("{tag}{separator}{base}"),
        None => tag.to_owned(),
    }
}

/// Merge our few settings into the profile's preferences, keeping the rest.
fn write_chromium_preferences(spec: &LaunchSpec) -> Result<()> {
    let dir = spec.data_dir.join("Default");
    create_private_dir(&dir)?;
    let path = dir.join("Preferences");
    let mut preferences: Value = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|_| Error::internal("the profile's Preferences file is damaged; restore a backup"))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error.into()),
    };
    let policy = match spec.settings.webrtc {
        WebRtcPolicy::ProxyOnly => "disable_non_proxied_udp",
        WebRtcPolicy::Default => "default",
    };
    let mut update = json!({
        "download": { "default_directory": spec.downloads_dir },
        "webrtc": { "ip_handling_policy": policy },
    });
    if !spec.settings.language.is_empty() {
        let languages = accept_languages(&spec.settings.language, ",");
        update["intl"] = json!({ "accept_languages": languages, "selected_languages": languages });
    }
    merge(&mut preferences, update);
    std::fs::write(path, serde_json::to_vec(&preferences)?)?;
    Ok(())
}

fn merge(target: &mut Value, update: Value) {
    match (target, update) {
        (Value::Object(target), Value::Object(update)) => {
            for (key, value) in update {
                merge(target.entry(key).or_insert(Value::Null), value);
            }
        }
        (target, update) => *target = update,
    }
}

fn firefox_arguments(spec: &LaunchSpec) -> Vec<String> {
    let mut args = vec![
        "-no-remote".into(),
        "-profile".into(),
        spec.data_dir.display().to_string(),
        "-width".into(),
        spec.settings.window_width.to_string(),
        "-height".into(),
        spec.settings.window_height.to_string(),
    ];
    if spec.headless {
        args.push("-headless".into());
    }
    if !spec.settings.start_url.is_empty() {
        args.push(spec.settings.start_url.clone());
    }
    args
}

fn firefox_preferences(spec: &LaunchSpec) -> String {
    let mut preferences = vec![
        ("browser.shell.checkDefaultBrowser", json!(false)),
        ("browser.download.dir", json!(spec.downloads_dir)),
        ("browser.download.folderList", json!(2)),
        ("network.proxy.type", json!(if spec.gateway.is_some() { 1 } else { 0 })),
        // Never fall back to a direct connection when the proxy fails.
        ("network.proxy.failover_direct", json!(false)),
        ("media.peerconnection.enabled", json!(spec.settings.webrtc == WebRtcPolicy::Default)),
        // Clears an earlier value when the setting is removed from the profile.
        ("general.useragent.override", json!(spec.settings.user_agent)),
    ];
    if let Some(gateway) = spec.gateway {
        preferences.extend([
            ("network.proxy.http", json!(gateway.ip().to_string())),
            ("network.proxy.http_port", json!(gateway.port())),
            ("network.proxy.ssl", json!(gateway.ip().to_string())),
            ("network.proxy.ssl_port", json!(gateway.port())),
            ("network.http.http3.enable", json!(false)),
            ("network.trr.mode", json!(5)),
        ]);
    }
    if !spec.settings.language.is_empty() {
        preferences.push(("intl.accept_languages", json!(accept_languages(&spec.settings.language, ", "))));
    }
    if spec.settings.user_agent.is_empty() {
        preferences.retain(|(name, _)| *name != "general.useragent.override");
    }
    preferences.iter().map(|(name, value)| format!("user_pref(\"{name}\", {value});\n")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn browser(kind: BrowserKind) -> Browser {
        Browser { kind, path: "browser".into(), version: None }
    }

    fn spec<'a>(browser: &'a Browser, settings: &'a ProfileSettings, dir: &'a Path) -> LaunchSpec<'a> {
        LaunchSpec {
            browser,
            data_dir: dir,
            downloads_dir: dir,
            settings,
            gateway: Some("127.0.0.1:4000".parse().unwrap()),
            automation: false,
            headless: false,
        }
    }

    #[test]
    fn chromium_gets_proxy_and_no_debug_port() {
        let settings = ProfileSettings { language: "id-ID".into(), ..Default::default() };
        let browser = browser(BrowserKind::Chrome);
        let args = chromium_arguments(&spec(&browser, &settings, Path::new("/p")));
        assert!(args.contains(&"--proxy-server=http://127.0.0.1:4000".to_owned()));
        assert!(args.contains(&"--accept-lang=id-ID,id".to_owned()));
        assert!(!args.iter().any(|a| a.contains("remote-debugging") || a.contains("no-sandbox")));
    }

    #[test]
    fn preferences_are_merged() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Default")).unwrap();
        let path = dir.path().join("Default/Preferences");
        std::fs::write(&path, r#"{"download":{"x":1},"keep":true}"#).unwrap();
        let (settings, browser) = (ProfileSettings::default(), browser(BrowserKind::Chrome));
        write_chromium_preferences(&spec(&browser, &settings, dir.path())).unwrap();
        let saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((&saved["download"]["x"], &saved["keep"]), (&json!(1), &json!(true)));
        assert_eq!(saved["webrtc"]["ip_handling_policy"], "disable_non_proxied_udp");
    }

    #[test]
    fn firefox_uses_gateway_without_direct_fallback() {
        let (settings, browser) = (ProfileSettings::default(), browser(BrowserKind::Firefox));
        let text = firefox_preferences(&spec(&browser, &settings, Path::new("/p")));
        assert!(text.contains("user_pref(\"network.proxy.type\", 1);"));
        assert!(text.contains("user_pref(\"network.proxy.ssl_port\", 4000);"));
        assert!(text.contains("user_pref(\"network.proxy.failover_direct\", false);"));
        assert!(!text.contains("useragent"));
    }
}
