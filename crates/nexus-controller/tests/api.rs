//! Tests of the running controller through its HTTP API.

use std::{path::PathBuf, sync::Arc, time::Duration};

use nexus_agent::{
    client,
    protocol::{generate_key, public_hex, RequestProof, HEADERS, HEARTBEAT_PATH},
};
use nexus_controller::Server;
use nexus_core::{
    config::Config,
    db::{Db, MigrationPolicy},
    logging::LogBuffer,
};
use reqwest::{Method, StatusCode};
use serde_json::{json, Value};

const PASSWORD: &str = "correct horse battery";

struct Nexus {
    base: String,
    dir: tempfile::TempDir,
    token: String,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<nexus_core::Result<()>>,
}

impl Nexus {
    async fn start() -> Self {
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
        let dir = tempfile::tempdir().unwrap();
        let mut config = Config { data_dir: dir.path().to_owned(), ..Default::default() };
        config.server.port = 0;
        let db = Db::open(&dir.path().join("nexus.db"), MigrationPolicy::RequireApproval).unwrap();
        let server = Server::new(config, db, LogBuffer::default()).unwrap();
        let base = format!("http://127.0.0.1:{}", server.port().unwrap());
        let token = server.setup_token().unwrap();
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(server.run(async {
            let _ = stopped.await;
        }));
        Self { base, dir, token, stop: Some(stop), task }
    }

    async fn owner(&self) -> Client {
        let client = Client::new(&self.base);
        let input = json!({ "token": self.token, "username": "owner", "password": PASSWORD });
        client.ok(Method::POST, "/api/setup", input).await;
        client
    }

    async fn user(&self, owner: &Client, role: &str) -> Client {
        owner.ok(Method::POST, "/api/users", json!({ "username": role, "password": PASSWORD, "role": role })).await;
        let client = Client::new(&self.base);
        client.ok(Method::POST, "/api/login", json!({ "username": role, "password": PASSWORD })).await;
        client
    }

    async fn shut_down(mut self) {
        self.stop.take().unwrap().send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(20), self.task).await.unwrap().unwrap().unwrap();
    }
}

#[derive(Clone)]
struct Client {
    http: reqwest::Client,
    base: String,
    cookie: Arc<std::sync::Mutex<String>>,
}

impl Client {
    fn new(base: &str) -> Self {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        Self { http, base: base.into(), cookie: Arc::default() }
    }

    async fn call(&self, method: Method, path: &str, body: Value) -> (StatusCode, Value) {
        let cookie = self.cookie.lock().unwrap().clone();
        let mut request = self
            .http
            .request(method.clone(), format!("{}{path}", self.base))
            .header("x-nexus-request", "1")
            .header("cookie", cookie);
        if method != Method::GET {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        if let Some(value) = response.headers().get("set-cookie") {
            let text = value.to_str().unwrap();
            assert!(text.contains("HttpOnly") && text.contains("SameSite=Strict"));
            *self.cookie.lock().unwrap() = text.split(';').next().unwrap().into();
        }
        (response.status(), response.json().await.unwrap_or_default())
    }

    async fn ok(&self, method: Method, path: &str, body: Value) -> Value {
        let (status, value) = self.call(method, path, body).await;
        assert!(status.is_success(), "{path}: {status} {value}");
        value
    }

    async fn get(&self, path: &str) -> Value {
        self.ok(Method::GET, path, Value::Null).await
    }

    async fn status(&self, method: Method, path: &str, body: Value) -> u16 {
        self.call(method, path, body).await.0.as_u16()
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn local_proxy(name: &str, port: u16) -> Value {
    json!({
        "proxy": { "name": name, "kind": "local", "protocol": "http", "host": "127.0.0.1", "port": port,
                   "username": "u", "allow_private_destinations": true },
        "password": "proxy-secret"
    })
}

#[tokio::test]
async fn setup_needs_the_code_and_works_once() {
    let nexus = Nexus::start().await;
    let client = Client::new(&nexus.base);
    let input = |token: &str| json!({ "token": token, "username": "owner", "password": PASSWORD });
    assert_eq!(client.get("/api/status").await["setup_required"], true);
    assert_eq!(client.status(Method::POST, "/api/setup", input("wrong")).await, 401);
    client.ok(Method::POST, "/api/setup", input(&nexus.token)).await;
    assert_eq!(client.get("/api/status").await["user"]["role"], "owner");
    assert_eq!(client.status(Method::POST, "/api/setup", input(&nexus.token)).await, 409);
    client.ok(Method::POST, "/api/logout", json!({})).await;
    assert_eq!(client.status(Method::GET, "/api/overview", Value::Null).await, 401);
    nexus.shut_down().await;
}

#[tokio::test]
async fn blocks_cross_site_and_rebinding_requests() {
    let nexus = Nexus::start().await;
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let without_header = http.post(format!("{}/api/login", nexus.base)).json(&json!({})).send().await.unwrap();
    assert_eq!(without_header.status(), 403);
    let rebinding = http.get(format!("{}/", nexus.base)).header("host", "evil.example:7870").send().await.unwrap();
    assert_eq!(rebinding.status(), 403);
    let page = http.get(format!("{}/", nexus.base)).send().await.unwrap();
    assert_eq!(page.status(), 200);
    assert!(page.headers()["content-security-policy"].to_str().unwrap().contains("frame-ancestors 'none'"));
}

#[tokio::test]
async fn roles_limit_every_kind_of_change() {
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let viewer = nexus.user(&owner, "viewer").await;
    let operator = nexus.user(&owner, "operator").await;
    let admin = nexus.user(&owner, "administrator").await;
    let environment = json!({ "environment": { "name": "e", "policy": "manual_direct" } });
    let changes = [
        (Method::POST, "/api/environments", environment.clone()),
        (Method::POST, "/api/proxies", local_proxy("p", 18080)),
        (Method::POST, "/api/nodes/token", json!({})),
        (Method::POST, "/api/users", json!({ "username": "eve", "password": PASSWORD, "role": "owner" })),
        (Method::POST, "/api/system/backup", json!({})),
        (Method::GET, "/api/audit", Value::Null),
        (Method::GET, "/api/logs", Value::Null),
    ];
    for client in [&viewer, &operator] {
        for (method, path, body) in &changes {
            assert_eq!(client.status(method.clone(), path, body.clone()).await, 403, "{path}");
        }
    }
    assert_eq!(viewer.status(Method::GET, "/api/network/report", Value::Null).await, 403);
    operator.get("/api/network/report").await;
    admin.ok(Method::POST, "/api/environments", environment).await;
    assert_eq!(admin.status(Method::GET, "/api/users", Value::Null).await, 403);
    let audit = owner.get("/api/audit?search=denied").await;
    assert!(audit.as_array().unwrap().is_empty(), "denied is an outcome, not text");
    assert!(owner.get("/api/audit").await.to_string().contains("\"denied\""));
    assert_eq!(owner.get("/api/audit/verify").await["broken_at"], Value::Null);
}

#[tokio::test]
async fn proxy_lifecycle_needs_approval_and_hides_the_password() {
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let echo = format!("{}/agent/v1/ip", nexus.base);
    owner
        .ok(
            Method::PUT,
            "/api/settings",
            json!({ "egress_echo_url": echo, "browser_path": "", "run_retention_days": 30 }),
        )
        .await;
    let port = free_port();
    let proxy = owner.ok(Method::POST, "/api/proxies", local_proxy("main", port)).await;
    assert_eq!(proxy["has_password"], true);
    let id = proxy["id"].as_str().unwrap();
    let path = |action: &str| format!("/api/proxies/{id}/{action}");
    assert_eq!(owner.status(Method::POST, &path("start"), json!({})).await, 428);
    assert_eq!(owner.status(Method::POST, &path("verify"), json!({})).await, 409);
    owner.ok(Method::POST, &path("start"), json!({ "approve": true })).await;
    let report = owner.ok(Method::POST, &path("verify"), json!({})).await;
    assert_eq!((&report["ok"], &report["auth_enforced"]), (&json!(true), &json!(true)), "{report}");
    let update = json!({ "proxy": local_proxy("renamed", port)["proxy"] });
    assert_eq!(owner.status(Method::PUT, &format!("/api/proxies/{id}"), update.clone()).await, 409);
    owner.ok(Method::POST, &path("stop"), json!({ "approve": true })).await;
    let renamed = owner.ok(Method::PUT, &format!("/api/proxies/{id}"), update).await;
    assert_eq!((&renamed["name"], &renamed["has_password"]), (&json!("renamed"), &json!(true)));

    let rdp = owner.call(Method::POST, "/api/proxies", local_proxy("rdp", 3389)).await;
    assert_eq!(rdp.0, 422);
    let everything = format!("{}{}", owner.get("/api/proxies").await, owner.get("/api/audit").await);
    assert!(!everything.contains("proxy-secret"));
    let database = std::fs::read(nexus.dir.path().join("nexus.db")).unwrap();
    assert!(!database.windows(12).any(|w| w == b"proxy-secret"));
}

#[tokio::test]
async fn required_proxy_blocks_the_launch_when_down() {
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let proxy = owner.ok(Method::POST, "/api/proxies", local_proxy("down", free_port())).await;
    let environment = json!({
        "environment": { "name": "strict", "policy": "proxy_required", "proxy_id": proxy["id"] },
        "first_profile": "main"
    });
    let environment = owner.ok(Method::POST, "/api/environments", environment).await;
    assert!(environment["problems"][0].as_str().unwrap().contains("not running"));
    let profile = &owner.get("/api/profiles").await[0];
    let path = format!("/api/profiles/{}/start", profile["id"].as_str().unwrap());
    let (status, error) = owner.call(Method::POST, &path, json!({})).await;
    assert_eq!(status, 409);
    assert!(error["error"]["message"].as_str().unwrap().contains("requires a working proxy"), "{error}");
    assert_eq!(owner.get("/api/profiles").await[0]["status"]["state"], "stopped");
    // A proxy in use cannot be deleted.
    let path = format!("/api/proxies/{}", proxy["id"].as_str().unwrap());
    assert_eq!(owner.status(Method::DELETE, &path, json!({})).await, 409);
}

#[tokio::test]
async fn environments_clone_export_import_and_delete() {
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let input = json!({ "environment": { "name": "one", "policy": "manual_direct" }, "first_profile": "main" });
    let one = owner.ok(Method::POST, "/api/environments", input).await;
    let id = one["id"].as_str().unwrap();
    owner.ok(Method::POST, &format!("/api/environments/{id}/clone"), json!({ "name": "two" })).await;
    let mut file = owner.get(&format!("/api/environments/{id}/export")).await;
    file["name"] = json!("three");
    let import = json!({ "file": file, "policy": "manual_direct" });
    let three = owner.ok(Method::POST, "/api/environments/import", import).await;
    assert_eq!(three["profile_count"], 1);
    assert_eq!(owner.get("/api/profiles").await.as_array().unwrap().len(), 3);
    owner.ok(Method::DELETE, &format!("/api/environments/{id}"), json!({ "purge": true })).await;
    assert_eq!(owner.get("/api/environments").await.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn agent_enrolls_reports_and_runs_signed_commands() {
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let token = owner.ok(Method::POST, "/api/nodes/token", json!({})).await["token"].as_str().unwrap().to_owned();
    let agent_dir = tempfile::tempdir().unwrap();
    let id = client::enroll(agent_dir.path(), &nexus.base, &token, "vps", None).await.unwrap();
    let second = tempfile::tempdir().unwrap();
    assert!(client::enroll(second.path(), &nexus.base, &token, "again", None).await.is_err(), "token is single use");

    let commands = format!("/api/nodes/{id}/commands");
    assert_eq!(owner.status(Method::POST, &commands, json!({ "action": "shell" })).await, 422);
    owner.ok(Method::POST, &commands, json!({ "action": "ping" })).await;
    let dir = agent_dir.path().to_owned();
    let agent = tokio::spawn(async move { client::run(&dir).await });
    let mut result = Value::Null;
    for _ in 0..100 {
        result = owner.get(&commands).await[0].clone();
        if result["status"] == "succeeded" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(result["status"], "succeeded", "{result}");
    let node = &owner.get("/api/nodes").await[0];
    assert_eq!(node["online"], true);
    assert!(node["metrics"]["memory_total"].as_u64().unwrap() > 0);
    agent.abort();

    // Forged and unknown callers.
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    for (node, expected) in [(id.as_str(), 401), ("missing", 410)] {
        let key = generate_key();
        assert_eq!(public_hex(&key).len(), 64);
        let proof = RequestProof::sign(&key, HEARTBEAT_PATH, node, b"{}");
        let mut request = http.post(format!("{}{HEARTBEAT_PATH}", nexus.base)).body("{}");
        for (name, value) in
            HEADERS.into_iter().zip([proof.node_id, proof.timestamp.to_string(), proof.nonce, proof.signature])
        {
            request = request.header(name, value);
        }
        assert_eq!(request.send().await.unwrap().status(), expected);
    }
}

/// The complete path: environment, own proxy, browser, automation, backup.
#[tokio::test]
async fn automation_runs_in_a_real_browser_through_the_proxy() {
    if !nexus_browser::detect::installed("").iter().any(|browser| browser.kind.is_chromium()) {
        assert!(std::env::var_os("NEXUS_REQUIRE_BROWSER").is_none(), "no browser installed");
        return;
    }
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let echo = format!("{}/agent/v1/ip", nexus.base);
    owner
        .ok(
            Method::PUT,
            "/api/settings",
            json!({ "egress_echo_url": echo, "browser_path": "", "run_retention_days": 30 }),
        )
        .await;
    let proxy = owner.ok(Method::POST, "/api/proxies", local_proxy("exit", free_port())).await;
    let proxy_id = proxy["id"].as_str().unwrap();
    owner.ok(Method::POST, &format!("/api/proxies/{proxy_id}/start"), json!({ "approve": true })).await;
    let input = json!({
        "environment": { "name": "work", "policy": "proxy_required", "proxy_id": proxy_id },
        "first_profile": "main"
    });
    owner.ok(Method::POST, "/api/environments", input).await;
    let profile_id = owner.get("/api/profiles").await[0]["id"].as_str().unwrap().to_owned();
    // The own proxy answers "blocked" for this name, which proves the route.
    let task = json!({
        "name": "check", "profile_id": profile_id, "headless": true, "timeout_s": 60,
        "steps": [
            { "action": "goto", "url": "http://nexus-check.invalid/" },
            { "action": "expect_text", "text": "NEXUS blocked" },
            { "action": "extract", "selector": "body", "name": "answer" },
            { "action": "screenshot", "name": "page" }
        ]
    });
    let task = owner.ok(Method::POST, "/api/automation/tasks", task).await;
    let path = format!("/api/automation/tasks/{}/run", task["id"].as_str().unwrap());
    let run = finished(&owner, &path).await;
    assert_eq!(run["status"], "succeeded", "{run}");
    let file = format!("/api/automation/runs/{}/files/step-4.png", run["id"].as_str().unwrap());
    assert_eq!(owner.status(Method::GET, &file, Value::Null).await, 200);
    assert_eq!(owner.status(Method::GET, &file.replace("step-4", "..%2f..%2fnexus"), Value::Null).await, 404);
    let stats = &owner.get("/api/proxies").await[0]["stats"];
    assert!(stats["total"].as_u64().unwrap() > 0, "{stats}");

    let backups = format!("/api/profiles/{profile_id}/backups");
    let backup = owner.ok(Method::POST, &backups, json!({})).await;
    let restore = format!("/api/profiles/{profile_id}/restore");
    assert_eq!(owner.status(Method::POST, &restore, json!({ "file": "../../nexus.db" })).await, 404);
    owner.ok(Method::POST, &restore, json!({ "file": backup["file"] })).await;
    let copy = format!("/api/profiles/{profile_id}/clone");
    let clone = owner.ok(Method::POST, &copy, json!({ "name": "copy", "copy_data": true })).await;
    let data: PathBuf = nexus.dir.path().join("profiles").join(clone["id"].as_str().unwrap()).join("data");
    assert!(data.join("Default").exists());

    // With the proxy stopped, the policy stops the run instead of going direct.
    owner.ok(Method::POST, &format!("/api/proxies/{proxy_id}/stop"), json!({ "approve": true })).await;
    let run = finished(&owner, &path).await;
    assert_eq!(run["status"], "failed");
    assert!(run["error"].as_str().unwrap().contains("requires a working proxy"), "{run}");
    nexus.shut_down().await;
}

async fn finished(client: &Client, start: &str) -> Value {
    let id = client.ok(Method::POST, start, json!({})).await["id"].clone();
    for _ in 0..600 {
        let runs = client.get("/api/automation/runs").await;
        let run = runs.as_array().unwrap().iter().find(|run| run["id"] == id).unwrap().clone();
        if !run["finished_at"].is_null() {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the run did not finish");
}
