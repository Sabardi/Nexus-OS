//! Honest description of what each identity setting does on this computer.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    /// A normal browser feature.
    Native,
    /// The browser reports a chosen value instead of the real one.
    Emulated,
    /// NEXUS does not change it; it is only described.
    DiagnosticOnly,
    Unsupported,
}

#[derive(Debug, Clone, Serialize)]
pub struct IdentityCapability {
    pub id: &'static str,
    pub support: Support,
    pub detail: &'static str,
}

pub fn identity() -> Vec<IdentityCapability> {
    let item = |id, support, detail| IdentityCapability { id, support, detail };
    vec![
        item(
            "storage",
            Support::Native,
            "Cookies, local storage, IndexedDB, cache, extensions and settings live in a separate folder per profile.",
        ),
        item("language", Support::Native, "Sets the browser's preferred languages."),
        item(
            "screen",
            Support::Native,
            "Sets the initial window size. The real screen size stays visible to websites.",
        ),
        item(
            "webrtc",
            Support::Native,
            "Limits WebRTC to the proxy, so it does not expose the computer's own address.",
        ),
        item(
            "user_agent",
            Support::Emulated,
            "Changes the user agent text only. Client hints and other signals still show the real browser.",
        ),
        if cfg!(windows) {
            item(
                "timezone",
                Support::Unsupported,
                "On Windows the browser always uses the system time zone. Automation runs can override it.",
            )
        } else {
            item("timezone", Support::Emulated, "The browser process starts with the chosen time zone.")
        },
        item(
            "device_test",
            Support::Emulated,
            "Emulates screen, touch and user agent text for testing websites. Websites can see that a test controls the browser.",
        ),
        item("webgl", Support::DiagnosticOnly, "Reports the real graphics hardware."),
        item("canvas", Support::DiagnosticOnly, "Renders as the real browser does."),
        item("audio", Support::DiagnosticOnly, "Behaves as the real browser does."),
        item("fonts", Support::DiagnosticOnly, "Shows the fonts installed on this computer."),
        item(
            "hardware_identity",
            Support::Unsupported,
            "NEXUS does not imitate other hardware. Profiles are separate browser data, not virtual machines.",
        ),
    ]
}
