//! Runs workflow steps in a browser started for automation.

use std::{path::Path, time::Duration};

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use nexus_core::store::automation::Step;
use serde_json::{json, Map, Value};
use tokio::sync::watch;

use crate::cdp::Page;

const POLL: Duration = Duration::from_millis(150);

/// Receives progress while a workflow runs.
pub trait Progress: Send {
    fn log(&mut self, message: String);

    /// Changes to `true` while the user has paused the workflow.
    fn paused(&self) -> watch::Receiver<bool>;
}

/// Execute all steps. Stops at the first failure. The caller applies the
/// overall time limit by dropping the future.
pub async fn run(
    devtools: &str,
    steps: &[Step],
    timezone: &str,
    artifacts: &Path,
    progress: &mut dyn Progress,
) -> Result<Map<String, Value>, String> {
    let mut page = Page::attach(devtools).await?;
    if !timezone.is_empty() {
        page.call("Emulation.setTimezoneOverride", json!({ "timezoneId": timezone })).await?;
    }
    let mut results = Map::new();
    let mut paused = progress.paused();
    for (index, step) in steps.iter().enumerate() {
        if *paused.borrow() {
            progress.log(format!("Paused before step {}", index + 1));
        }
        // An error means that nobody can pause any more.
        let _ = paused.wait_for(|paused| !paused).await;
        progress.log(format!("Step {}: {}", index + 1, describe(step)));
        run_step(&mut page, step, artifacts, index, &mut results)
            .await
            .map_err(|error| format!("step {} ({}): {error}", index + 1, describe(step)))?;
    }
    Ok(results)
}

/// Typed text can be a password, so it is never part of the description.
fn describe(step: &Step) -> String {
    match step {
        Step::Goto { url } => format!("open {}", url.split(['?', '#']).next().unwrap_or_default()),
        Step::Wait { ms } => format!("wait {ms} ms"),
        Step::WaitFor { selector } => format!("wait for {selector}"),
        Step::Click { selector } => format!("click {selector}"),
        Step::Type { selector, .. } => format!("type into {selector}"),
        Step::ExpectText { text } => format!("expect text \"{text}\""),
        Step::Extract { selector, name } => format!("read {selector} as {name}"),
        Step::Screenshot { name } => format!("screenshot {name}"),
    }
}

async fn run_step(
    page: &mut Page,
    step: &Step,
    artifacts: &Path,
    index: usize,
    results: &mut Map<String, Value>,
) -> Result<(), String> {
    match step {
        Step::Goto { url } => {
            let reply = page.call("Page.navigate", json!({ "url": url })).await?;
            if let Some(error) = reply["errorText"].as_str().filter(|e| !e.is_empty()) {
                return Err(error.to_owned());
            }
            poll(page, "document.readyState === 'complete' || null").await?;
        }
        Step::Wait { ms } => tokio::time::sleep(Duration::from_millis(*ms)).await,
        Step::WaitFor { selector } => {
            poll(page, &format!("document.querySelector({}) ? true : null", literal(selector))).await?;
        }
        Step::Click { selector } => {
            let script = format!(
                "(() => {{ const e = document.querySelector({}); if (!e) return null;
                   e.scrollIntoView({{ block: 'center' }}); const r = e.getBoundingClientRect();
                   return r.width && r.height ? [r.x + r.width / 2, r.y + r.height / 2] : null; }})()",
                literal(selector)
            );
            let point = poll(page, &script).await?;
            for kind in ["mousePressed", "mouseReleased"] {
                let event = json!({ "type": kind, "x": point[0], "y": point[1], "button": "left", "clickCount": 1 });
                page.call("Input.dispatchMouseEvent", event).await?;
            }
        }
        Step::Type { selector, text } => {
            let script = format!(
                "(() => {{ const e = document.querySelector({}); if (!e) return null; e.focus(); return true; }})()",
                literal(selector)
            );
            poll(page, &script).await?;
            page.call("Input.insertText", json!({ "text": text })).await?;
        }
        Step::ExpectText { text } => {
            let script = format!("document.body && document.body.innerText.includes({}) ? true : null", literal(text));
            poll(page, &script).await?;
        }
        Step::Extract { selector, name } => {
            let script = format!(
                "(() => {{ const e = document.querySelector({}); return e ? (e.innerText ?? e.textContent) : null; }})()",
                literal(selector)
            );
            results.insert(name.clone(), poll(page, &script).await?);
        }
        Step::Screenshot { name } => {
            let reply = page.call("Page.captureScreenshot", json!({ "format": "png" })).await?;
            let image = BASE64
                .decode(reply["data"].as_str().unwrap_or_default())
                .map_err(|_| "the browser returned an invalid image")?;
            // The file name comes from the step number, never from user text.
            let file = format!("step-{}.png", index + 1);
            nexus_core::config::create_private_dir(artifacts).map_err(|e| e.message)?;
            std::fs::write(artifacts.join(&file), image).map_err(|e| e.to_string())?;
            results.insert(name.clone(), json!({ "screenshot": file }));
        }
    }
    Ok(())
}

fn literal(text: &str) -> String {
    Value::from(text).to_string()
}

/// Repeat an expression until it is not `null`. Bounded by the workflow timeout.
async fn poll(page: &mut Page, expression: &str) -> Result<Value, String> {
    loop {
        match page.evaluate(expression).await {
            Ok(Value::Null) => {}
            Ok(value) => return Ok(value),
            // The page is being replaced during navigation; try again on the new one.
            Err(error) if error.contains("context") => {}
            Err(error) => return Err(error),
        }
        tokio::time::sleep(POLL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_and_queries_are_not_described() {
        let step = Step::Type { selector: "#p".into(), text: "hunter2".into() };
        assert!(!describe(&step).contains("hunter2"));
        let step = Step::Goto { url: "https://a.example/x?token=1".into() };
        assert_eq!(describe(&step), "open https://a.example/x");
    }
}
