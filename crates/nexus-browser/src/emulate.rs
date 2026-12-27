//! Device tests: another screen size, pixel ratio, touch input, user agent
//! text, language and time zone, through the same browser functions as the
//! device mode of the developer tools. While a test runs, the browser tells
//! websites that it is remote controlled, and it keeps reporting the real
//! processor, memory, graphics, audio and fonts.

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

#[derive(Debug, Clone)]
pub struct Emulation {
    pub width: u32,
    pub height: u32,
    pub pixel_ratio: f64,
    pub touch: bool,
    pub mobile: bool,
    pub user_agent: Option<String>,
    pub language: String,
    pub timezone: String,
}

impl Emulation {
    fn commands(&self) -> Vec<(&'static str, Value)> {
        let (width, height) = (self.width, self.height);
        let mut commands = vec![
            (
                "Emulation.setDeviceMetricsOverride",
                json!({
                    "width": width, "height": height, "screenWidth": width, "screenHeight": height,
                    "deviceScaleFactor": self.pixel_ratio, "mobile": self.mobile,
                }),
            ),
            (
                "Emulation.setTouchEmulationEnabled",
                json!({ "enabled": self.touch, "maxTouchPoints": if self.touch { 5 } else { 1 } }),
            ),
        ];
        if let Some(agent) = &self.user_agent {
            let mut parameters = json!({ "userAgent": agent });
            if !self.language.is_empty() {
                parameters["acceptLanguage"] = json!(self.language);
            }
            commands.push(("Emulation.setUserAgentOverride", parameters));
        }
        if !self.language.is_empty() {
            commands.push(("Emulation.setLocaleOverride", json!({ "locale": self.language })));
        }
        if !self.timezone.is_empty() {
            commands.push(("Emulation.setTimezoneOverride", json!({ "timezoneId": self.timezone })));
        }
        commands
    }
}

/// Apply the settings to every tab until the browser closes. The first tab
/// opens `url` once its settings are active.
pub async fn run(devtools: &str, emulation: &Emulation, url: &str) -> Result<(), String> {
    let (mut socket, _) =
        tokio_tungstenite::connect_async(devtools).await.map_err(|e| format!("cannot connect to the browser: {e}"))?;
    let mut next_id = 0_u64;
    let mut message = |method: &str, params: Value, session: Option<&str>| {
        next_id += 1;
        let mut message = json!({ "id": next_id, "method": method, "params": params });
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        Message::text(message.to_string())
    };
    // New tabs wait until their settings are active, so no page loads without them.
    let attach = json!({ "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true });
    socket.send(message("Target.setAutoAttach", attach, None)).await.map_err(|e| e.to_string())?;
    let mut first = true;
    while let Some(Ok(received)) = socket.next().await {
        let Message::Text(text) = received else { continue };
        let Ok(event) = serde_json::from_str::<Value>(&text) else { continue };
        if let Some(error) = event["error"]["message"].as_str() {
            tracing::warn!("device test: {error}");
        }
        if event["method"] != "Target.attachedToTarget" {
            continue;
        }
        let Some(session) = event["params"]["sessionId"].as_str() else { continue };
        let mut messages = Vec::new();
        if event["params"]["targetInfo"]["type"] == "page" {
            messages.extend(
                emulation.commands().into_iter().map(|(method, params)| message(method, params, Some(session))),
            );
            if std::mem::take(&mut first) {
                messages.push(message("Page.navigate", json!({ "url": url }), Some(session)));
            }
        }
        messages.push(message("Runtime.runIfWaitingForDebugger", json!({}), Some(session)));
        for message in messages {
            // A closed tab or browser is the normal end, not an error.
            if socket.send(message).await.is_err() {
                return Ok(());
            }
        }
    }
    Ok(())
}
