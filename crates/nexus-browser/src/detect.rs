use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use nexus_core::{store::profiles::BrowserChoice, Error, ErrorKind, Result};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserKind {
    Chrome,
    Edge,
    Chromium,
    Brave,
    Firefox,
}

impl BrowserKind {
    /// In the order `auto` prefers them.
    pub const ALL: [Self; 5] = [Self::Chrome, Self::Edge, Self::Chromium, Self::Brave, Self::Firefox];

    pub fn is_chromium(self) -> bool {
        self != Self::Firefox
    }

    fn matches(self, choice: BrowserChoice) -> bool {
        matches!(
            (choice, self),
            (BrowserChoice::Auto, _)
                | (BrowserChoice::Chrome, Self::Chrome)
                | (BrowserChoice::Edge, Self::Edge)
                | (BrowserChoice::Chromium, Self::Chromium)
                | (BrowserChoice::Brave, Self::Brave)
                | (BrowserChoice::Firefox, Self::Firefox)
        )
    }

    fn from_file_name(path: &Path) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        if name.contains("firefox") {
            Self::Firefox
        } else if name.contains("edge") {
            Self::Edge
        } else if name.contains("brave") {
            Self::Brave
        } else if name.contains("chromium") {
            Self::Chromium
        } else {
            Self::Chrome
        }
    }

    fn candidates(self) -> Vec<PathBuf> {
        if cfg!(windows) {
            let relative = match self {
                Self::Chrome => r"Google\Chrome\Application\chrome.exe",
                Self::Edge => r"Microsoft\Edge\Application\msedge.exe",
                Self::Chromium => r"Chromium\Application\chrome.exe",
                Self::Brave => r"BraveSoftware\Brave-Browser\Application\brave.exe",
                Self::Firefox => r"Mozilla Firefox\firefox.exe",
            };
            ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
                .iter()
                .filter_map(std::env::var_os)
                .map(|root| PathBuf::from(root).join(relative))
                .collect()
        } else if cfg!(target_os = "macos") {
            let app = match self {
                Self::Chrome => "Google Chrome.app/Contents/MacOS/Google Chrome",
                Self::Edge => "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
                Self::Chromium => "Chromium.app/Contents/MacOS/Chromium",
                Self::Brave => "Brave Browser.app/Contents/MacOS/Brave Browser",
                Self::Firefox => "Firefox.app/Contents/MacOS/firefox",
            };
            let home = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Applications").join(app));
            std::iter::once(Path::new("/Applications").join(app)).chain(home).collect()
        } else {
            let names: &[&str] = match self {
                Self::Chrome => &["google-chrome-stable", "google-chrome"],
                Self::Edge => &["microsoft-edge-stable", "microsoft-edge"],
                Self::Chromium => &["chromium", "chromium-browser"],
                Self::Brave => &["brave-browser"],
                Self::Firefox => &["firefox", "firefox-esr"],
            };
            let path = std::env::var_os("PATH").unwrap_or_default();
            let folders: Vec<_> = std::env::split_paths(&path).collect();
            names.iter().flat_map(|name| folders.iter().map(move |folder| folder.join(name))).collect()
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Browser {
    pub kind: BrowserKind,
    pub path: PathBuf,
    pub version: Option<String>,
}

/// Find installed browsers. A configured path comes first.
pub fn installed(custom_path: &str) -> Vec<Browser> {
    let custom = (!custom_path.is_empty())
        .then(|| PathBuf::from(custom_path))
        .filter(|path| path.is_file())
        .map(|path| (BrowserKind::from_file_name(&path), path));
    let detected = BrowserKind::ALL
        .into_iter()
        .filter_map(|kind| Some((kind, kind.candidates().into_iter().find(|path| path.is_file())?)));
    let mut browsers: Vec<Browser> = Vec::new();
    for (kind, path) in custom.into_iter().chain(detected) {
        if !browsers.iter().any(|browser| browser.path == path) {
            let version = version(&path);
            browsers.push(Browser { kind, path, version });
        }
    }
    browsers
}

pub fn choose(browsers: &[Browser], choice: BrowserChoice) -> Result<Browser> {
    browsers.iter().find(|browser| browser.kind.matches(choice)).cloned().ok_or_else(|| {
        let message = match choice {
            BrowserChoice::Auto => {
                "no supported browser is installed; install Chrome, Edge, Chromium, Brave or Firefox".into()
            }
            other => format!("{other:?} is not installed on this computer"),
        };
        Error::new(ErrorKind::Unsupported, message)
    })
}

fn version(path: &Path) -> Option<String> {
    let looks_like_version = |text: &str| text.contains('.') && text.starts_with(|c: char| c.is_ascii_digit());
    if cfg!(windows) {
        // `chrome.exe --version` opens a window; the version folder beside it is enough.
        return std::fs::read_dir(path.parent()?)
            .ok()?
            .flatten()
            .filter(|entry| entry.path().is_dir())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| looks_like_version(name))
            .max_by_key(|name| name.split('.').map(|part| part.parse().unwrap_or(0)).collect::<Vec<u32>>());
    }
    let output = Command::new(path).arg("--version").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&output.stdout).split_whitespace().find(|word| looks_like_version(word)).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_by_kind() {
        let browser = |kind, path: &str| Browser { kind, path: path.into(), version: None };
        let all = [browser(BrowserKind::Edge, "e"), browser(BrowserKind::Firefox, "f")];
        assert_eq!(choose(&all, BrowserChoice::Auto).unwrap().kind, BrowserKind::Edge);
        assert_eq!(choose(&all, BrowserChoice::Firefox).unwrap().kind, BrowserKind::Firefox);
        assert_eq!(choose(&all, BrowserChoice::Chrome).unwrap_err().kind, ErrorKind::Unsupported);
        assert_eq!(BrowserKind::from_file_name(Path::new("/x/firefox-esr")), BrowserKind::Firefox);
        assert_eq!(BrowserKind::from_file_name(Path::new("msedge.exe")), BrowserKind::Edge);
    }
}
