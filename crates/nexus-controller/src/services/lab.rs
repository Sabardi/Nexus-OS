//! Browser inspections, device tests and network inspections.

use std::{net::IpAddr, time::Duration};

use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use nexus_browser::{detect, emulate::Emulation};
use nexus_core::{
    secrets::random_token,
    store::{
        self,
        environments::RoutePolicy,
        inspections::BrowserInspection,
        profiles::{Profile, WebRtcPolicy},
    },
    Error, Result,
};
use nexus_lab::{
    consistency::{self, Expected},
    device::{Category, Device},
    diagnostics,
    inspection::{self, Property},
    ip, Check,
};
use nexus_net::{discovery, egress, proxy::Upstream};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

use super::{network, profiles::Start, App};

const INSPECTION_LIMIT: Duration = Duration::from_secs(90);
const MAX_RESULT: usize = 512 * 1024;

/// Everything about one browser inspection.
#[derive(Serialize, Deserialize)]
pub struct InspectionReport {
    pub properties: Vec<Property>,
    pub consistency: consistency::Report,
    /// Facts about this computer, as opposed to what the browser reports.
    pub computer: Value,
    /// Name of the device settings, if the browser was emulating.
    pub device: Option<String>,
    pub headless: bool,
}

#[derive(Clone)]
struct Reception {
    host: String,
    stun: String,
    results: mpsc::Sender<Vec<Property>>,
}

/// A page on a loopback port that lives only as long as one inspection.
struct InspectionPage {
    url: String,
    results: mpsc::Receiver<Vec<Property>>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for InspectionPage {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl InspectionPage {
    async fn open(stun: String) -> Result<Self> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let host = listener.local_addr()?.to_string();
        let (sender, results) = mpsc::channel(1);
        // Only the browser that got this address can find the page.
        let path = format!("/{}", random_token());
        let page = Router::new()
            .route("/", get(|| async { asset("text/html; charset=utf-8", inspection::PAGE) }))
            .route("/inspect.js", get(|| async { asset("text/javascript", inspection::SCRIPT) }))
            .route("/settings", get(|State(r): State<Reception>| async move { Json(json!({ "stun": r.stun })) }))
            .route("/result", post(receive))
            .layer(DefaultBodyLimit::max(MAX_RESULT))
            .with_state(Reception { host: host.clone(), stun, results: sender });
        // Nesting serves the page itself without a slash, and its files are relative.
        let router = Router::new().nest_service(&path, page);
        let server = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, router).await {
                tracing::error!("inspection page: {error}");
            }
        });
        Ok(Self { url: format!("http://{host}{path}/"), results, server })
    }
}

fn asset(kind: &'static str, text: &'static str) -> Response {
    let policy = "default-src 'none'; script-src 'self'; connect-src 'self'; style-src 'unsafe-inline'";
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "no-store"),
        (header::CONTENT_SECURITY_POLICY, policy),
        (header::REFERRER_POLICY, "no-referrer"),
    ];
    (headers, text).into_response()
}

async fn receive(State(reception): State<Reception>, headers: HeaderMap, body: Bytes) -> StatusCode {
    let expected_host = headers.get(header::HOST).is_some_and(|host| host == reception.host.as_str());
    match inspection::parse(&body) {
        Ok(properties) if expected_host => {
            // A second answer has no reader any more, which is fine.
            let _ = reception.results.try_send(properties);
            StatusCode::NO_CONTENT
        }
        _ => StatusCode::BAD_REQUEST,
    }
}

/// Properties that device settings replace, so they are not measurements.
fn mark_emulated(properties: &mut [Property], device: &Device) {
    let mut ids = vec!["screen_size", "available_size", "window_size", "device_pixel_ratio", "orientation"];
    ids.extend(["max_touch_points", "touch_events", "pointer"]);
    if !device.user_agent.is_empty() {
        // Browsers empty the client hints when the user agent text is replaced.
        ids.extend(["user_agent", "client_hints"]);
    }
    if !device.language.is_empty() {
        ids.extend(["language", "languages"]);
    }
    if !device.timezone.is_empty() {
        ids.extend(["timezone", "utc_offset_minutes"]);
    }
    for property in properties {
        property.emulated = ids.contains(&property.id.as_str());
    }
}

impl App {
    /// The device settings that are assigned to a profile.
    pub fn device_of(&self, profile: &Profile) -> Result<Option<(String, Device)>> {
        let Some(id) = &profile.device_id else { return Ok(None) };
        let stored = store::devices::get(&self.db, id)?;
        Ok(Some((stored.name, serde_json::from_value(stored.config)?)))
    }

    /// Check a device against the browser installed here.
    pub async fn check_device(&self, device: &Device) -> Result<Vec<Check>> {
        let custom_path = self.settings()?.browser_path;
        let browsers = tokio::task::spawn_blocking(move || detect::installed(&custom_path))
            .await
            .map_err(|_| Error::internal("browser detection failed"))?;
        let best = browsers.iter().find(|b| b.kind.is_chromium()).or(browsers.first());
        Ok(device.check(best.map(|b| (b.version.as_deref().unwrap_or(""), b.kind.is_chromium()))))
    }

    /// Open the profile's own browser on the inspection page, read what it
    /// reports, close it again and compare that with the configuration.
    pub async fn inspect_profile(&self, id: &str, use_device: bool, headless: bool) -> Result<BrowserInspection> {
        let profile = store::profiles::get(&self.db, id)?;
        let environment = store::environments::get(&self.db, &profile.environment_id)?;
        let settings = self.settings()?;
        let device = if use_device {
            Some(self.device_of(&profile)?.ok_or_else(|| Error::invalid("this profile has no device settings"))?)
        } else {
            None
        };
        let mut page = InspectionPage::open(settings.stun_url.clone()).await?;
        self.start_profile(
            id,
            Start { headless, open: Some(page.url.clone()), device: device.clone(), ..Default::default() },
        )
        .await?;
        let upstream = self.route(&environment, &profile)?.map(|mut upstreams| upstreams.remove(0));
        let measured = async {
            tokio::select! {
                result = tokio::time::timeout(INSPECTION_LIMIT, page.results.recv()) => match result {
                    Ok(Some(properties)) => Ok(properties),
                    _ => Err(Error::internal("the browser did not send its result in time")),
                },
                () = self.profiles.until_closed(id) => Err(Error::conflict("the browser was closed before the inspection ended")),
            }
        };
        let addresses = async {
            let echo = &settings.egress_echo_url;
            let through = async {
                match &upstream {
                    Some(upstream) => egress::proxy_ip(upstream, echo).await.ok(),
                    None => None,
                }
            };
            tokio::join!(through, async { egress::direct_ip(echo, None).await.ok() })
        };
        let (measured, (egress_ip, direct_ip)) = tokio::join!(measured, addresses);
        self.profiles.stop(id).await?;
        let mut properties = measured?;
        if let Some((_, device)) = &device {
            mark_emulated(&mut properties, device);
        }
        let expected = Expected {
            os: std::env::consts::OS.into(),
            language: profile.settings.language.clone(),
            timezone: profile.settings.timezone.clone(),
            webrtc_proxy_only: profile.settings.webrtc == WebRtcPolicy::ProxyOnly,
            device: device.as_ref().map(|(_, device)| device.clone()),
            needs_proxy: upstream.is_some() || environment.policy != RoutePolicy::ManualDirect,
            egress_ip,
            direct_ip,
            own_addresses: discovery::own_addresses(),
        };
        let consistency = consistency::evaluate(&properties, &expected);
        let score = consistency.score;
        let report = InspectionReport {
            properties,
            consistency,
            computer: json!({
                "system": nexus_agent::client::os_name(),
                "architecture": std::env::consts::ARCH,
                "processors": std::thread::available_parallelism().map(usize::from).ok(),
                "direct_ip": direct_ip,
                "egress_ip": egress_ip,
            }),
            device: device.map(|(name, _)| name),
            headless,
        };
        store::inspections::add_browser(&self.db, id, &profile.name, score, &json!(report))
    }

    fn subject(&self, proxy_id: Option<&str>) -> Result<Option<Upstream>> {
        proxy_id.map(|id| self.upstream(&store::proxies::get(&self.db, id)?)).transpose()
    }

    /// Public addresses of the direct connection, or of a proxy.
    pub async fn inspect_ip(&self, proxy_id: Option<&str>) -> Result<ip::Egress> {
        let settings = self.settings()?;
        let upstream = self.subject(proxy_id)?;
        let report = ip::inspect(upstream.as_ref(), &settings.egress_echo_url, &settings.egress_echo_url_v6).await;
        self.remember("ip", report.proxy.as_deref(), &json!(report))?;
        Ok(report)
    }

    pub async fn describe_ip(&self, address: IpAddr) -> Result<Vec<ip::Metadata>> {
        let settings = self.settings()?;
        ip::describe(address, &settings.geoip_city_db, &settings.geoip_asn_db).await
    }

    pub async fn diagnose(&self, proxy_id: Option<&str>) -> Result<Vec<Check>> {
        let settings = self.settings()?;
        let upstream = self.subject(proxy_id)?;
        let resolvers = match network::inspect().await?.dns {
            discovery::Section::Available(list) => Ok(list),
            discovery::Section::Unavailable(reason) => Err(reason),
        };
        let checks = diagnostics::run(diagnostics::Subject {
            upstream: upstream.as_ref(),
            v4_url: &settings.egress_echo_url,
            v6_url: &settings.egress_echo_url_v6,
            resolvers,
        })
        .await;
        self.remember("diagnostics", upstream.as_ref().map(|u| u.name.as_str()), &json!(checks))?;
        Ok(checks)
    }

    fn remember(&self, kind: &str, proxy: Option<&str>, report: &Value) -> Result<()> {
        if self.settings()?.keep_network_history {
            store::inspections::add_network(&self.db, kind, proxy.unwrap_or(""), report)?;
        }
        Ok(())
    }

    /// Keep the device settings active in a running browser.
    pub(super) fn emulate(&self, devtools: String, device: &Device, browser_version: Option<&str>, url: String) {
        let emulation = Emulation {
            width: device.width,
            height: device.height,
            pixel_ratio: device.pixel_ratio,
            touch: device.touch,
            mobile: matches!(device.category, Category::Mobile | Category::Tablet),
            user_agent: device.user_agent_for(browser_version),
            language: device.language.clone(),
            timezone: device.timezone.clone(),
        };
        tokio::spawn(async move {
            if let Err(error) = nexus_browser::emulate::run(&devtools, &emulation, &url).await {
                tracing::error!("device test: {error}");
            }
        });
    }
}
