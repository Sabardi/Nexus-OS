//! Does what a browser reports fit its configuration and its connection?
//!
//! The score counts passed checks. It says nothing about whether a browser can
//! be recognised or tracked.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    device::Device,
    inspection::{value, Property},
    Check, Outcome,
};

/// The configuration that the measurements are compared with.
#[derive(Debug, Clone, Default)]
pub struct Expected {
    /// `windows`, `macos` or `linux`: the system NEXUS runs on.
    pub os: String,
    pub language: String,
    pub timezone: String,
    pub webrtc_proxy_only: bool,
    pub device: Option<Device>,
    /// The profile must not use the direct connection.
    pub needs_proxy: bool,
    pub egress_ip: Option<IpAddr>,
    pub direct_ip: Option<IpAddr>,
    /// Addresses of this computer's network adapters.
    pub own_addresses: Vec<IpAddr>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    /// Share of passed checks in percent. `None` if nothing could be decided.
    pub score: Option<u8>,
    pub checks: Vec<Check>,
}

fn text<'a>(properties: &'a [Property], id: &str) -> Option<&'a str> {
    value(properties, id)?.as_str()
}

fn system_of(text: &str) -> Option<&'static str> {
    let text = text.to_ascii_lowercase();
    // Android also says Linux, so the order matters.
    [
        ("android", "android"),
        ("iphone", "ios"),
        ("ipad", "ios"),
        ("win", "windows"),
        ("mac", "macos"),
        ("cros", "chromeos"),
        ("chrome os", "chromeos"),
        ("linux", "linux"),
    ]
    .into_iter()
    .find(|(word, _)| text.contains(word))
    .map(|(_, system)| system)
}

pub fn evaluate(properties: &[Property], expected: &Expected) -> Report {
    let mut checks = vec![
        system(properties, expected),
        version(properties),
        language(properties, expected),
        timezone(properties, expected),
        screen(properties),
        storage(properties),
        webrtc(properties, expected),
        route(expected),
    ];
    if let Some(device) = &expected.device {
        checks.push(device_applied(properties, device));
    }
    let decided = checks.iter().filter(|c| c.outcome != Outcome::Unknown).count();
    let passed = checks.iter().filter(|c| c.outcome == Outcome::Pass).count();
    let score = (decided > 0).then(|| (passed * 100 / decided) as u8);
    Report { score, checks }
}

fn system(properties: &[Property], expected: &Expected) -> Check {
    const FROM: &[&str] = &["user_agent", "client_hints", "platform"];
    let Some(agent) = text(properties, "user_agent").and_then(system_of) else {
        return Check::new("system", Outcome::Unknown, "The user agent names no known system").based_on(FROM);
    };
    let hints = value(properties, "client_hints").and_then(|h| h["platform"].as_str()).and_then(system_of);
    let platform = text(properties, "platform").and_then(system_of);
    let found =
        format!("user agent: {agent}, client hints: {}, platform: {}", hints.unwrap_or("-"), platform.unwrap_or("-"));
    // Android browsers report a Linux platform.
    let platform_fits = platform.is_none_or(|p| p == agent || (agent == "android" && p == "linux"));
    let check = if hints.is_some_and(|h| h != agent) || !platform_fits {
        Check::new("system", Outcome::Warning, "The browser names different systems in different places")
            .advise("Remove the user agent text from the profile or device settings to report the real one")
    } else if agent != expected.os {
        Check::new("system", Outcome::Warning, "The browser names another system than this computer has")
            .advise("Expected during a device test. Otherwise remove the user agent text from the profile")
    } else {
        Check::new("system", Outcome::Pass, "The browser names the system of this computer everywhere")
    };
    check.found(found).based_on(FROM)
}

fn version(properties: &[Property]) -> Check {
    const FROM: &[&str] = &["user_agent", "client_hints"];
    let agent = text(properties, "user_agent")
        .and_then(|agent| agent.split("Chrome/").nth(1))
        .and_then(|rest| rest.split('.').next());
    let hinted = value(properties, "client_hints").and_then(|h| h["brands"].as_array()).and_then(|brands| {
        brands.iter().filter_map(Value::as_str).find_map(|brand| brand.strip_prefix("Chromium "))?.split('.').next()
    });
    match (agent, hinted) {
        (Some(agent), Some(hinted)) if agent == hinted => {
            Check::new("version", Outcome::Pass, "User agent and client hints name the same browser version")
                .found(agent)
        }
        (Some(agent), Some(hinted)) => {
            Check::new("version", Outcome::Warning, "User agent and client hints name different browser versions")
                .found(format!("{agent} / {hinted}"))
                .advise("Update or remove the user agent text")
        }
        _ => Check::new(
            "version",
            Outcome::Unknown,
            "This browser gives only one version, so there is nothing to compare",
        ),
    }
    .based_on(FROM)
}

fn language(properties: &[Property], expected: &Expected) -> Check {
    const FROM: &[&str] = &["language", "languages"];
    let wanted = expected.device.as_ref().map(|d| d.language.as_str()).filter(|l| !l.is_empty());
    let wanted = wanted.unwrap_or(&expected.language);
    let Some(main) = text(properties, "language") else {
        return Check::new("language", Outcome::Unknown, "The browser gave no language").based_on(FROM);
    };
    let first = value(properties, "languages").and_then(|l| l[0].as_str());
    let check = if first.is_some_and(|first| first != main) {
        Check::new("language", Outcome::Warning, "The main language is not the first in the list of languages")
            .advise("Set the language in the profile, not inside the browser")
    } else if !wanted.is_empty() && !main.eq_ignore_ascii_case(wanted) {
        Check::new("language", Outcome::Fail, "The browser does not use the configured language")
            .advise("Restart the browser. The language is applied when it starts")
    } else {
        Check::new("language", Outcome::Pass, "The language is as configured")
    };
    check.found(main).based_on(FROM)
}

fn timezone(properties: &[Property], expected: &Expected) -> Check {
    const FROM: &[&str] = &["timezone"];
    let wanted = expected.device.as_ref().map(|d| d.timezone.as_str()).filter(|z| !z.is_empty());
    let wanted = wanted.unwrap_or(&expected.timezone);
    match text(properties, "timezone") {
        None => Check::new("timezone", Outcome::Unknown, "The browser gave no time zone"),
        Some(zone) if wanted.is_empty() || zone == wanted => {
            Check::new("timezone", Outcome::Pass, "The time zone is as configured").found(zone)
        }
        Some(zone) => Check::new("timezone", Outcome::Warning, "The browser does not use the configured time zone")
            .found(format!("{zone} / {wanted}"))
            .advise("On Windows, browsers always use the system time zone. A device test or automation can change it"),
    }
    .based_on(FROM)
}

fn screen(properties: &[Property]) -> Check {
    const FROM: &[&str] = &["screen_size", "available_size", "window_size"];
    let size = |id: &str, field: &str| value(properties, id).and_then(|v| v[field].as_f64());
    let (Some(width), Some(height)) = (size("screen_size", "width"), size("screen_size", "height")) else {
        return Check::new("screen", Outcome::Unknown, "The browser gave no screen size").based_on(FROM);
    };
    let fits = |id: &str, w: &str, h: &str, slack: f64| {
        size(id, w).is_none_or(|v| v <= width + slack) && size(id, h).is_none_or(|v| v <= height + slack)
    };
    // Maximised windows can reach a few pixels beyond the screen.
    if fits("available_size", "width", "height", 0.0) && fits("window_size", "outer_width", "outer_height", 20.0) {
        Check::new("screen", Outcome::Pass, "Window and usable area fit the reported screen")
    } else {
        Check::new("screen", Outcome::Warning, "The window is larger than the reported screen")
            .advise("Choose a smaller window size in the profile")
    }
    .found(format!("{width}x{height}"))
    .based_on(FROM)
}

fn storage(properties: &[Property]) -> Check {
    const FROM: &[&str] = &["cookies", "local_storage", "session_storage", "indexed_db"];
    let broken: Vec<&str> =
        FROM.iter().copied().filter(|id| value(properties, id).and_then(Value::as_bool) != Some(true)).collect();
    if broken.is_empty() {
        Check::new("storage", Outcome::Pass, "Cookies and website storage work")
    } else {
        Check::new("storage", Outcome::Fail, "Cookies or website storage do not work")
            .found(broken.join(", "))
            .advise("Check the privacy settings and extensions of this profile")
    }
    .based_on(FROM)
}

fn webrtc(properties: &[Property], expected: &Expected) -> Check {
    const FROM: &[&str] = &["webrtc", "webrtc_local", "webrtc_public"];
    let mut candidates: Vec<&Value> = Vec::new();
    for id in &FROM[1..] {
        candidates.extend(value(properties, id).and_then(Value::as_array).into_iter().flatten());
    }
    let exposed: Vec<IpAddr> = candidates.iter().filter_map(|c| c["address"].as_str()?.parse().ok()).collect();
    if value(properties, "webrtc").is_none() {
        return Check::new("webrtc", Outcome::Pass, "WebRTC is switched off, so it exposes no address").based_on(FROM);
    }
    if value(properties, "webrtc_local").is_none() {
        return Check::new("webrtc", Outcome::Unknown, "WebRTC could not be tested").based_on(FROM);
    }
    let own = |ip: &&IpAddr| {
        expected.own_addresses.contains(ip) || (expected.needs_proxy && expected.direct_ip == Some(**ip))
    };
    let leaked: Vec<String> = exposed.iter().filter(own).map(ToString::to_string).collect();
    if leaked.is_empty() {
        Check::new("webrtc", Outcome::Pass, "WebRTC shows no address of this computer")
    } else if expected.webrtc_proxy_only {
        Check::new("webrtc", Outcome::Fail, "WebRTC shows an address of this computer although the profile hides it")
            .advise("Check for extensions or browser policies that change WebRTC")
    } else {
        Check::new("webrtc", Outcome::Warning, "WebRTC shows an address of this computer")
            .advise("Set WebRTC in the profile to hide this computer's address")
    }
    .found(leaked.join(", "))
    .based_on(FROM)
}

fn route(expected: &Expected) -> Check {
    const FROM: &[&str] = &["egress_ip", "direct_ip"];
    if !expected.needs_proxy {
        return Check::new("route", Outcome::Pass, "The profile uses the direct connection, as configured")
            .based_on(FROM);
    }
    match (expected.egress_ip, expected.direct_ip) {
        (None, _) => Check::new("route", Outcome::Fail, "The proxy of this profile gave no working connection")
            .advise("Test the proxy on the Proxies page"),
        (Some(egress), Some(direct)) if egress == direct => {
            Check::new("route", Outcome::Warning, "The proxy leaves through the same address as this computer")
                .found(egress.to_string())
                .advise("Use a proxy on another server if you need another address")
        }
        (Some(egress), Some(_)) => {
            Check::new("route", Outcome::Pass, "Traffic leaves through the proxy").found(egress.to_string())
        }
        (Some(egress), None) => {
            Check::new("route", Outcome::Unknown, "The proxy works, but the direct address is unknown for comparison")
                .found(egress.to_string())
        }
    }
    .based_on(FROM)
}

fn device_applied(properties: &[Property], device: &Device) -> Check {
    const FROM: &[&str] = &["screen_size", "device_pixel_ratio", "max_touch_points"];
    let number = |id: &str| value(properties, id).and_then(Value::as_f64);
    let size = value(properties, "screen_size");
    let (Some(size), Some(ratio)) = (size, number("device_pixel_ratio")) else {
        return Check::new("device", Outcome::Unknown, "The device settings could not be measured").based_on(FROM);
    };
    let applied = size["width"] == device.width
        && size["height"] == device.height
        && (ratio - device.pixel_ratio).abs() < 0.01
        && (number("max_touch_points").unwrap_or(0.0) > 0.0) == device.touch;
    if applied {
        Check::new("device", Outcome::Pass, "The emulated screen and touch input are active")
    } else {
        Check::new("device", Outcome::Fail, "The browser does not report the device settings")
            .advise("Close the browser and start the device test again")
    }
    .found(format!("{}x{} @{ratio}", size["width"], size["height"]))
    .based_on(FROM)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{device::templates, inspection::property};
    use serde_json::json;

    fn browser() -> Vec<Property> {
        vec![
            property("user_agent", json!("Mozilla/5.0 (X11; Linux x86_64) Chrome/150.0.0.0 Safari/537.36")),
            property("client_hints", json!({ "platform": "Linux", "brands": ["Not A 9", "Chromium 150.0.7.1"] })),
            property("platform", json!("Linux x86_64")),
            property("language", json!("id-ID")),
            property("languages", json!(["id-ID", "id"])),
            property("timezone", json!("Asia/Makassar")),
            property("screen_size", json!({ "width": 1920, "height": 1080 })),
            property("available_size", json!({ "width": 1920, "height": 1040 })),
            property("window_size", json!({ "outer_width": 1280, "outer_height": 800 })),
            property("device_pixel_ratio", json!(1)),
            property("cookies", json!(true)),
            property("local_storage", json!(true)),
            property("session_storage", json!(true)),
            property("indexed_db", json!(true)),
            property("webrtc", json!(true)),
            property("webrtc_local", json!([])),
        ]
    }

    fn expected() -> Expected {
        Expected {
            os: "linux".into(),
            language: "id-ID".into(),
            timezone: "Asia/Makassar".into(),
            webrtc_proxy_only: true,
            needs_proxy: true,
            egress_ip: Some("198.51.100.7".parse().unwrap()),
            direct_ip: Some("203.0.113.5".parse().unwrap()),
            own_addresses: vec!["192.168.1.4".parse().unwrap()],
            device: None,
        }
    }

    fn outcome(report: &Report, id: &str) -> Outcome {
        report.checks.iter().find(|c| c.id == id).unwrap().outcome
    }

    #[test]
    fn an_ordinary_profile_passes() {
        let report = evaluate(&browser(), &expected());
        assert_eq!(report.score, Some(100), "{report:?}");
        assert!(report.checks.iter().all(|c| c.recommendation.is_none() && !c.evidence.is_empty()));
    }

    #[test]
    fn mismatches_are_found_and_explained() {
        let mut properties = browser();
        let mut set = |id: &str, value: Value| properties.iter_mut().find(|p| p.id == id).unwrap().value = value;
        set("user_agent", json!("Mozilla/5.0 (Windows NT 10.0) Chrome/120.0.0.0"));
        set("language", json!("en-US"));
        set("languages", json!(["en-US"]));
        set("cookies", json!(false));
        set("webrtc_local", json!([{ "type": "host", "address": "192.168.1.4" }]));
        let report = evaluate(&properties, &Expected { egress_ip: None, ..expected() });
        for (id, wanted) in [
            ("system", Outcome::Warning),
            ("version", Outcome::Warning),
            ("language", Outcome::Fail),
            ("storage", Outcome::Fail),
            ("webrtc", Outcome::Fail),
            ("route", Outcome::Fail),
            ("timezone", Outcome::Pass),
        ] {
            assert_eq!(outcome(&report, id), wanted, "{id}");
        }
        assert!(report.checks.iter().filter(|c| c.outcome != Outcome::Pass).all(|c| c.recommendation.is_some()));
    }

    #[test]
    fn missing_measurements_are_unknown() {
        let report = evaluate(&[], &Expected { device: Some(templates().remove(0).device), ..expected() });
        for id in ["system", "version", "language", "timezone", "screen", "device"] {
            assert_eq!(outcome(&report, id), Outcome::Unknown, "{id}");
        }
    }
}
