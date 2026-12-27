//! Tests of the running controller through its HTTP API.

use std::{path::PathBuf, sync::Arc, time::Duration};

use nexus_agent::{
    actions::Standalone,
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
    let agent = tokio::spawn(async move { client::run(&dir, Arc::new(Standalone)).await });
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

/// Repeat a request until its answer satisfies the check.
async fn wait_for(client: &Client, path: &str, ready: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        let value = client.get(path).await;
        if ready(&value) {
            return value;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("{path} did not reach the expected state: {}", client.get(path).await);
}

#[tokio::test]
async fn a_server_shares_its_connection_with_one_code() {
    let (server, computer) = (Nexus::start().await, Nexus::start().await);
    let (server_owner, owner) = (server.owner().await, computer.owner().await);
    let echo = format!("{}/agent/v1/ip", server.base);
    let settings = json!({ "egress_echo_url": echo, "browser_path": "", "run_retention_days": 30 });
    owner.ok(Method::PUT, "/api/settings", settings).await;

    let share = json!({ "name": "share", "port": free_port() });
    assert_eq!(server_owner.status(Method::POST, "/api/proxies/share", share.clone()).await, 428, "needs approval");
    let mut approved = share.clone();
    approved["approve"] = json!(true);
    let shared = server_owner.ok(Method::POST, "/api/proxies/share", approved).await;
    assert_eq!((&shared["status"], &shared["has_password"]), (&json!("running"), &json!(true)));
    let path = format!("/api/proxies/{}", shared["id"].as_str().unwrap());
    let code = server_owner.ok(Method::POST, &format!("{path}/code"), json!({ "host": "127.0.0.1" })).await;
    let code = code["code"].as_str().unwrap().to_owned();
    let connect = |name: &str, own: bool| json!({ "name": name, "code": code, "ownership_confirmed": own });
    assert_eq!(owner.status(Method::POST, "/api/proxies/connect", connect("vps", false)).await, 422);

    // The server protects its own private network, and the test service is in it.
    let connected = owner.ok(Method::POST, "/api/proxies/connect", connect("vps", true)).await;
    assert_eq!(connected["report"]["ok"], false);

    server_owner.ok(Method::POST, &format!("{path}/stop"), json!({ "approve": true })).await;
    let fields = ["name", "kind", "protocol", "host", "port", "username", "autostart"];
    let mut proxy = json!({ "allow_private_destinations": true });
    for field in fields {
        proxy[field] = shared[field].clone();
    }
    server_owner.ok(Method::PUT, &path, json!({ "proxy": proxy })).await;
    server_owner.ok(Method::POST, &format!("{path}/start"), json!({ "approve": true })).await;
    let verify = format!("/api/proxies/{}/verify", connected["proxy"]["id"].as_str().unwrap());
    let report = owner.ok(Method::POST, &verify, json!({})).await;
    assert_eq!((&report["ok"], &report["egress_ip"]), (&json!(true), &json!("127.0.0.1")), "{report}");
    // Secrets stay out of the audit log and out of lists.
    let secret = &code[20..];
    assert!(!server_owner.get("/api/audit").await.to_string().contains(secret));
    assert!(!owner.get("/api/proxies").await.to_string().contains(secret));
}

#[tokio::test]
async fn two_step_sign_in() {
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let started = owner.ok(Method::POST, "/api/me/mfa/start", json!({})).await;
    let secret = started["secret"].as_str().unwrap();
    assert!(started["qr"].as_array().unwrap().len() > 20);
    let code = |offset: i64| nexus_core::mfa::code(secret, chrono::Utc::now().timestamp() + offset).unwrap();
    assert_eq!(owner.status(Method::POST, "/api/me/mfa/enable", json!({ "code": "abc" })).await, 422);
    let first = code(0);
    let enabled = owner.ok(Method::POST, "/api/me/mfa/enable", json!({ "code": first })).await;
    let recovery = enabled["recovery_codes"][0].as_str().unwrap().to_owned();

    let login = |code: Option<&str>| json!({ "username": "owner", "password": PASSWORD, "code": code });
    let client = Client::new(&nexus.base);
    let (status, body) = client.call(Method::POST, "/api/login", login(None)).await;
    assert_eq!((status.as_u16(), &body["error"]["code"]), (401, &json!("mfa_required")));
    assert_eq!(client.status(Method::POST, "/api/login", login(Some(&first))).await, 401, "a code works once");
    client.ok(Method::POST, "/api/login", login(Some(&code(30)))).await;
    assert_eq!(client.get("/api/status").await["user"]["mfa_enabled"], true);
    client.ok(Method::POST, "/api/login", login(Some(&recovery))).await;
    assert_eq!(client.status(Method::POST, "/api/login", login(Some(&recovery))).await, 401);

    assert_eq!(owner.status(Method::POST, "/api/me/mfa/disable", json!({ "password": "wrong" })).await, 422);
    owner.ok(Method::POST, "/api/me/mfa/disable", json!({ "password": PASSWORD })).await;
    client.ok(Method::POST, "/api/login", login(None)).await;
}

#[tokio::test]
async fn a_node_is_controlled_only_with_its_owners_permission() {
    let (main, server) = (Nexus::start().await, Nexus::start().await);
    let (owner, server_owner) = (main.owner().await, server.owner().await);
    let port = free_port();
    let proxy = server_owner.ok(Method::POST, "/api/proxies", local_proxy("exit", port)).await;
    // Port 0 in the test configuration stands for a random one, so the code gets the real address here.
    let token = owner.ok(Method::POST, "/api/nodes/token", json!({})).await;
    assert!(token["code"].as_str().unwrap().starts_with("nexus-node-"));
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let invitation = json!({ "controller": main.base, "token": token["token"], "ca": null });
    let code = format!("nexus-node-{}", URL_SAFE_NO_PAD.encode(invitation.to_string()));
    let joined = server_owner.ok(Method::POST, "/api/membership", json!({ "code": code, "name": "vps" })).await;
    assert_eq!((&joined["controller"], &joined["remote_control"]), (&json!(main.base), &json!(false)));

    let node = wait_for(&owner, "/api/nodes", |nodes| !nodes[0]["metrics"].is_null()).await[0].clone();
    let commands = format!("/api/nodes/{}/commands", node["id"].as_str().unwrap());
    assert_eq!(owner.status(Method::POST, &commands, json!({ "action": "inventory" })).await, 422, "not allowed yet");

    server_owner.ok(Method::POST, "/api/membership/remote-control", json!({ "allowed": true })).await;
    let allowed = |nodes: &Value| {
        let all = nodes[0]["capabilities"].as_array().unwrap();
        all.iter().any(|c| c["id"] == "remote_control" && c["status"] == "supported")
    };
    wait_for(&owner, "/api/nodes", allowed).await;
    assert_eq!(owner.status(Method::POST, &commands, json!({ "action": "start_proxy" })).await, 422, "no target");
    for (action, state) in [("start_proxy", "running"), ("stop_proxy", "stopped")] {
        owner.ok(Method::POST, &commands, json!({ "action": action, "target": proxy["id"] })).await;
        let done = wait_for(&owner, &commands, |all| all[0]["status"] == "succeeded").await;
        assert_eq!(done[0]["result"]["proxies"][0]["status"], state, "{done}");
        assert_eq!(server_owner.get("/api/proxies").await[0]["status"], state);
    }
    server_owner.ok(Method::DELETE, "/api/membership", json!({})).await;
    assert_eq!(server_owner.get("/api/membership").await["controller"], Value::Null);
}

#[tokio::test]
async fn many_profiles_and_sharing_with_the_team() {
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let environment = |name: &str| json!({ "environment": { "name": name, "policy": "manual_direct" } });
    let shop = owner.ok(Method::POST, "/api/environments", environment("shop")).await;
    let private = owner.ok(Method::POST, "/api/environments", environment("private")).await;
    let many = |environment: &Value, count: usize| json!({ "profile": { "environment_id": environment["id"], "name": "Seller", "tags": ["shop"] }, "count": count });
    owner.ok(Method::POST, "/api/profiles/bulk", many(&shop, 3)).await;
    owner.ok(Method::POST, "/api/profiles/bulk", many(&shop, 2)).await;
    owner.ok(Method::POST, "/api/profiles/bulk", many(&private, 1)).await;
    assert_eq!(owner.status(Method::POST, "/api/profiles/bulk", many(&shop, 0)).await, 422);
    let profiles = owner.get("/api/profiles").await;
    let names: Vec<_> = profiles.as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Seller", "Seller 1", "Seller 2", "Seller 3", "Seller 4", "Seller 5"]);
    assert_eq!(profiles[0]["tags"], json!(["shop"]));
    let hidden = profiles[0]["id"].as_str().unwrap();
    owner.ok(Method::POST, "/api/proxies", local_proxy("other", free_port())).await;

    let operator = nexus.user(&owner, "operator").await;
    assert_eq!(operator.get("/api/profiles").await.as_array().unwrap().len(), 6);
    let users = owner.get("/api/users").await;
    let id = users.as_array().unwrap().iter().find(|u| u["username"] == "operator").unwrap()["id"].as_str().unwrap();
    let share = format!("/api/users/{id}/environments");
    owner.ok(Method::PUT, &share, json!({ "environments": [shop["id"]] })).await;
    assert_eq!(operator.get("/api/profiles").await.as_array().unwrap().len(), 5);
    assert_eq!(operator.get("/api/environments").await.as_array().unwrap().len(), 1);
    assert_eq!(operator.get("/api/proxies").await, json!([]));
    let overview = operator.get("/api/overview").await;
    assert_eq!((&overview["profiles"], &overview["proxies"]), (&json!(5), &json!(0)));
    let private_id = private["id"].as_str().unwrap();
    for (method, path, status) in [
        (Method::POST, format!("/api/profiles/{hidden}/start"), 404),
        (Method::POST, format!("/api/profiles/{hidden}/stop"), 404),
        (Method::GET, format!("/api/profiles/{hidden}/backups"), 404),
        (Method::POST, format!("/api/environments/{private_id}/start"), 404),
        (Method::GET, "/api/network/report".into(), 403),
    ] {
        assert_eq!(operator.status(method, &path, json!({})).await, status, "{path}");
    }
    owner.ok(Method::PUT, &share, json!({ "environments": null })).await;
    assert_eq!(operator.get("/api/profiles").await.as_array().unwrap().len(), 6);
}

fn has_browser() -> bool {
    let found = nexus_browser::detect::installed("").iter().any(|browser| browser.kind.is_chromium());
    assert!(found || std::env::var_os("NEXUS_REQUIRE_BROWSER").is_none(), "no browser installed");
    found
}

#[tokio::test]
async fn browsers_are_inspected_with_and_without_device_settings() {
    if !has_browser() {
        return;
    }
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let echo = format!("{}/agent/v1/ip", nexus.base);
    let settings = json!({ "egress_echo_url": echo, "browser_path": "", "run_retention_days": 30 });
    owner.ok(Method::PUT, "/api/v1/settings", settings).await;
    let proxy = owner.ok(Method::POST, "/api/v1/proxies", local_proxy("exit", free_port())).await;
    owner
        .ok(
            Method::POST,
            &format!("/api/v1/proxies/{}/start", proxy["id"].as_str().unwrap()),
            json!({ "approve": true }),
        )
        .await;

    let templates = owner.get("/api/v1/devices").await["templates"].clone();
    let phone = templates.as_array().unwrap().iter().find(|t| t["id"] == "mobile").unwrap()["device"].clone();
    let checks = owner.ok(Method::POST, "/api/v1/devices/check", phone.clone()).await;
    assert!(checks.as_array().unwrap().iter().all(|check| check["outcome"] == "pass"), "{checks}");
    let mut broken = phone.clone();
    broken["width"] = json!(1);
    let save = |name: &str, config: &Value| json!({ "name": name, "config": config });
    assert_eq!(owner.status(Method::POST, "/api/v1/devices", save("bad", &broken)).await, 422);
    let device = owner.ok(Method::POST, "/api/v1/devices", save("Phone", &phone)).await;

    let environment = json!({ "environment": { "name": "lab", "policy": "proxy_required", "proxy_id": proxy["id"] } });
    let environment = owner.ok(Method::POST, "/api/v1/environments", environment).await;
    let profile = json!({
        "environment_id": environment["id"], "name": "main", "device_id": device["id"],
        "settings": { "language": "id-ID" }
    });
    let profile = owner.ok(Method::POST, "/api/v1/profiles", profile).await;

    let inspect = |device: bool| json!({ "profile_id": profile["id"], "device": device, "headless": true });
    let real = owner.ok(Method::POST, "/api/v1/fingerprint/inspect", inspect(false)).await;
    let test = owner.ok(Method::POST, "/api/v1/fingerprint/inspect", inspect(true)).await;
    let property = |report: &Value, id: &str| {
        report["report"]["properties"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap().clone()
    };
    let check = |report: &Value, id: &str| {
        let all = report["report"]["consistency"]["checks"].as_array().unwrap();
        all.iter().find(|c| c["id"] == id).unwrap()["outcome"].clone()
    };
    assert_eq!(property(&real, "language")["value"], "id-ID");
    assert_eq!(property(&real, "language")["emulated"], false);
    for id in ["storage", "language", "webrtc"] {
        assert_eq!(check(&real, id), "pass", "{id}: {real}");
    }
    // The proxy of this test leaves through this computer.
    assert_eq!(check(&real, "route"), "warning");
    assert_eq!(property(&real, "webrtc_public")["status"], "not_tested");

    let screen = property(&test, "screen_size");
    assert_eq!((&screen["value"]["width"], &screen["emulated"]), (&json!(412), &json!(true)), "{screen}");
    assert_eq!(check(&test, "device"), "pass");
    assert!(property(&test, "user_agent")["value"].as_str().unwrap().contains("Android"));
    // Real hardware is reported as it is, and the test does not hide itself.
    for id in ["hardware_concurrency", "canvas", "audio_rendering"] {
        assert_eq!(property(&test, id)["emulated"], false);
    }
    assert_eq!(property(&test, "hardware_concurrency")["value"], property(&real, "hardware_concurrency")["value"]);
    assert_eq!(property(&test, "remote_controlled")["value"], true);
    assert_eq!(test["report"]["device"], "Phone");
    assert_eq!(owner.get("/api/v1/profiles").await[0]["status"]["state"], "stopped");

    let (first, second) = (real["id"].as_str().unwrap(), test["id"].as_str().unwrap());
    let path = format!("/api/v1/fingerprint/compare?first={first}&second={second}");
    let differences = owner.get(&path).await;
    let relation =
        |id: &str| differences.as_array().unwrap().iter().find(|d| d["id"] == id).unwrap()["relation"].clone();
    assert_eq!((relation("screen_size"), relation("local_storage")), (json!("different"), json!("same")));
    assert_eq!(owner.get("/api/v1/fingerprint/history").await.as_array().unwrap().len(), 2);
    owner.ok(Method::DELETE, &format!("/api/v1/fingerprint/history/{first}"), json!({})).await;
    assert_eq!(owner.get("/api/v1/fingerprint/history").await.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn network_is_inspected_and_history_can_be_deleted() {
    let nexus = Nexus::start().await;
    let owner = nexus.owner().await;
    let echo = format!("{}/agent/v1/ip", nexus.base);
    let settings = json!({
        "egress_echo_url": echo, "egress_echo_url_v6": echo, "browser_path": "", "run_retention_days": 30
    });
    owner.ok(Method::PUT, "/api/v1/settings", settings.clone()).await;
    let direct = owner.ok(Method::POST, "/api/v1/network/ip", json!({ "proxy_id": null })).await;
    assert_eq!((&direct["v4"]["address"], &direct["v6"]["address"]), (&json!("127.0.0.1"), &Value::Null));
    assert_eq!(owner.status(Method::POST, "/api/v1/network/ip/metadata", json!({ "address": "10.0.0.1" })).await, 422);
    let checks = owner.ok(Method::POST, "/api/v1/network/diagnostics", json!({ "proxy_id": null })).await;
    let https = checks.as_array().unwrap().iter().find(|c| c["id"] == "https_v4").unwrap();
    assert_eq!(https["outcome"], "pass");
    assert_eq!(owner.get("/api/v1/network/history").await.as_array().unwrap().len(), 2);
    owner.ok(Method::DELETE, "/api/v1/network/history", json!({})).await;
    let mut off = settings;
    off["keep_network_history"] = json!(false);
    owner.ok(Method::PUT, "/api/v1/settings", off).await;
    owner.ok(Method::POST, "/api/v1/network/ip", json!({ "proxy_id": null })).await;
    assert_eq!(owner.get("/api/v1/network/history").await, json!([]));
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
    // A paused run waits before its next step and then completes.
    let id = owner.ok(Method::POST, &path, json!({})).await["id"].as_str().unwrap().to_owned();
    let pause = format!("/api/automation/runs/{id}/pause");
    owner.ok(Method::POST, &pause, json!({ "paused": true })).await;
    tokio::time::sleep(Duration::from_secs(6)).await;
    let current = owner.get("/api/automation/runs").await[0].clone();
    assert_eq!((&current["id"], &current["status"], &current["paused"]), (&json!(id), &json!("running"), &json!(true)));
    owner.ok(Method::POST, &pause, json!({ "paused": false })).await;
    let resumed = wait_for_run(&owner, &json!(id)).await;
    assert_eq!(resumed["status"], "succeeded", "{resumed}");
    assert_eq!(owner.status(Method::POST, &pause, json!({ "paused": true })).await, 409);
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
    wait_for_run(client, &id).await
}

async fn wait_for_run(client: &Client, id: &Value) -> Value {
    for _ in 0..600 {
        let runs = client.get("/api/automation/runs").await;
        let run = runs.as_array().unwrap().iter().find(|run| run["id"] == *id).unwrap().clone();
        if !run["finished_at"].is_null() {
            return run;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the run did not finish");
}
