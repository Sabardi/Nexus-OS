//! Minimal Chrome DevTools Protocol client. Requests are strictly sequential.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpStream;
use tokio_tungstenite::{tungstenite::Message, MaybeTlsStream, WebSocketStream};

const REPLY_LIMIT: Duration = Duration::from_secs(60);

pub struct Page {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    next_id: u64,
    session: Option<String>,
}

impl Page {
    /// Connect to the browser and attach to its first page.
    pub async fn attach(address: &str) -> Result<Self, String> {
        let (socket, _) = tokio_tungstenite::connect_async(address)
            .await
            .map_err(|e| format!("cannot connect to the browser: {e}"))?;
        let mut page = Self { socket, next_id: 0, session: None };
        let targets = page.call("Target.getTargets", json!({})).await?;
        let target = targets["targetInfos"]
            .as_array()
            .and_then(|all| all.iter().find(|target| target["type"] == "page"))
            .and_then(|target| target["targetId"].as_str())
            .ok_or("the browser has no open page")?
            .to_owned();
        let attached = page.call("Target.attachToTarget", json!({ "targetId": target, "flatten": true })).await?;
        page.session = attached["sessionId"].as_str().map(str::to_owned);
        Ok(page)
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let mut request = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = &self.session {
            request["sessionId"] = json!(session);
        }
        let exchange = async {
            self.socket.send(Message::text(request.to_string())).await.map_err(|e| e.to_string())?;
            while let Some(message) = self.socket.next().await {
                let Message::Text(text) = message.map_err(|e| e.to_string())? else { continue };
                let reply: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
                if reply["id"] == id {
                    return match reply["error"]["message"].as_str() {
                        Some(error) => Err(error.to_owned()),
                        None => Ok(reply["result"].clone()),
                    };
                }
            }
            Err("the browser was closed".to_owned())
        };
        tokio::time::timeout(REPLY_LIMIT, exchange).await.map_err(|_| format!("{method} timed out"))?
    }

    /// Evaluate one of our own expressions. Workflow text only enters as JSON literals.
    pub async fn evaluate(&mut self, expression: &str) -> Result<Value, String> {
        let reply = self.call("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true })).await?;
        if let Some(error) = reply["exceptionDetails"]["exception"]["description"].as_str() {
            return Err(error.lines().next().unwrap_or("script error").to_owned());
        }
        Ok(reply["result"]["value"].clone())
    }
}
