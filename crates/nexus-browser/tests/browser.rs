//! Drives a real Chromium-family browser. Skipped where none is installed,
//! unless NEXUS_REQUIRE_BROWSER is set (as in CI).

use std::{path::Path, time::Duration};

use nexus_browser::{
    automation::{run, Progress},
    detect,
    launch::{launch, LaunchSpec, RunningBrowser},
    Browser,
};
use nexus_core::store::{automation::Step, profiles::ProfileSettings};
use nexus_net::proxy::{start, Accept, Direct, ProxyHandle, ProxyOptions, Route};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

struct Log(Vec<String>);
impl Progress for Log {
    fn log(&mut self, message: String) {
        self.0.push(message);
    }
    fn paused(&self) -> tokio::sync::watch::Receiver<bool> {
        tokio::sync::watch::channel(false).1
    }
}

fn browser() -> Option<Browser> {
    let found = detect::installed("").into_iter().find(|b| b.kind.is_chromium());
    assert!(found.is_some() || std::env::var_os("NEXUS_REQUIRE_BROWSER").is_none(), "no browser installed");
    found
}

const PAGE: &str = r#"<!doctype html><title>t</title>
<p id=lang></p><p id=zone></p><p id=stored></p><p id=ice>pending</p>
<input id=name><button id=go onclick="out.textContent='Hello '+document.getElementById('name').value">go</button><p id=out></p>
<script>
lang.textContent = navigator.languages.join();
zone.textContent = Intl.DateTimeFormat().resolvedOptions().timeZone;
stored.textContent = localStorage.seen || 'first';
localStorage.seen = 'again';
const found = [];
const pc = new RTCPeerConnection();
pc.createDataChannel('x');
pc.onicecandidate = e => { if (e.candidate) found.push(e.candidate.candidate); else ice.textContent = 'candidates:' + found.length; };
pc.createOffer().then(o => pc.setLocalDescription(o));
</script>"#;

async fn site() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let _ = stream.read(&mut [0; 4096]).await;
                let answer = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                    PAGE.len()
                );
                let _ = stream.write_all(answer.as_bytes()).await;
            });
        }
    });
    port
}

async fn gateway(route: Route) -> ProxyHandle {
    start(ProxyOptions {
        name: "gateway".into(),
        listen: "127.0.0.1:0".parse().unwrap(),
        accept: Accept::Http,
        auth: None,
        tls: None,
        route,
        max_connections: 64,
        connect_timeout: Duration::from_secs(5),
        idle_timeout: Duration::from_secs(30),
    })
    .await
    .unwrap()
}

async fn open(
    browser: &Browser,
    dir: &Path,
    settings: &ProfileSettings,
    gateway: Option<&ProxyHandle>,
) -> RunningBrowser {
    launch(LaunchSpec {
        browser,
        data_dir: &dir.join("data"),
        downloads_dir: &dir.join("downloads"),
        settings,
        gateway: gateway.map(ProxyHandle::address),
        automation: true,
        headless: true,
    })
    .await
    .unwrap()
}

fn extract(name: &str) -> Step {
    Step::Extract { selector: format!("#{name}"), name: name.into() }
}

#[tokio::test]
async fn profiles_are_isolated_persistent_and_use_their_gateway() {
    let Some(browser) = browser() else { return };
    let port = site().await;
    let dir = tempfile::tempdir().unwrap();
    let settings = ProfileSettings { language: "id-ID".into(), timezone: "Asia/Makassar".into(), ..Default::default() };
    let steps = vec![
        Step::Goto { url: format!("http://127.0.0.1:{port}/") },
        extract("lang"),
        extract("zone"),
        extract("stored"),
        Step::ExpectText { text: "candidates:".into() },
        extract("ice"),
        Step::Type { selector: "#name".into(), text: "Budi \"x\"".into() },
        Step::Click { selector: "#go".into() },
        Step::ExpectText { text: "Hello Budi \"x\"".into() },
        Step::Screenshot { name: "end".into() },
    ];
    let mut stored = Vec::new();
    for profile in ["a", "a", "b"] {
        let folder = dir.path().join(profile);
        let mut running = open(&browser, &folder, &settings, None).await;
        let mut log = Log(Vec::new());
        let result = tokio::time::timeout(
            Duration::from_secs(60),
            run(running.devtools.as_deref().unwrap(), &steps, "", &folder.join("shots"), &mut log),
        )
        .await
        .unwrap()
        .unwrap();
        running.stop().await;
        assert_eq!(result["lang"], "id-ID,id");
        assert_eq!(result["ice"], "candidates:0", "WebRTC must not reveal local addresses");
        if !cfg!(windows) {
            assert_eq!(result["zone"], "Asia/Makassar");
        }
        assert!(folder.join("shots/step-10.png").metadata().unwrap().len() > 100);
        assert_eq!(log.0.len(), steps.len());
        stored.push(result["stored"].as_str().unwrap().to_owned());
    }
    assert_eq!(stored, ["first", "again", "first"], "data persists per profile and is not shared");
}

#[tokio::test]
async fn traffic_goes_through_the_gateway_and_stops_with_it() {
    let Some(browser) = browser() else { return };
    let dir = tempfile::tempdir().unwrap();
    let settings = ProfileSettings::default();
    let gateway = gateway(Route::Direct(Direct { allow_private: true, ..Default::default() })).await;
    let mut running = open(&browser, dir.path(), &settings, Some(&gateway)).await;
    let devtools = running.devtools.clone().unwrap();
    let visit = |text: &str| {
        vec![Step::Goto { url: "http://nexus-check.invalid/".into() }, Step::ExpectText { text: text.into() }]
    };
    let shots = dir.path().join("shots");
    let mut log = Log(Vec::new());
    // The gateway answers for a name that no resolver knows: proof that the
    // browser asked the gateway and did not resolve or connect by itself.
    tokio::time::timeout(Duration::from_secs(30), run(&devtools, &visit("NEXUS blocked"), "", &shots, &mut log))
        .await
        .unwrap()
        .unwrap();
    assert!(gateway.stats().total > 0);
    gateway.stop().await;
    let port = site().await;
    // Reachable directly, but the browser must not try that without its gateway.
    let host = std::env::var("HOSTNAME").ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "example.com".into());
    let steps = vec![Step::Goto { url: format!("http://{host}:{port}/") }];
    let error = tokio::time::timeout(Duration::from_secs(30), run(&devtools, &steps, "", &shots, &mut log))
        .await
        .unwrap()
        .unwrap_err();
    assert!(error.contains("ERR_PROXY_CONNECTION_FAILED"), "{error}");
    running.stop().await;
}
