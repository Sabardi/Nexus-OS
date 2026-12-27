//! Device settings for testing how websites behave on other screens, like the
//! device mode of browser developer tools. Real hardware is never imitated:
//! processor, memory, graphics, audio and fonts stay those of this computer.

use nexus_core::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::{Check, Outcome};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Desktop,
    Laptop,
    Tablet,
    Mobile,
}

impl Category {
    fn is_handheld(self) -> bool {
        matches!(self, Self::Tablet | Self::Mobile)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Device {
    pub category: Category,
    pub width: u32,
    pub height: u32,
    pub pixel_ratio: f64,
    pub touch: bool,
    /// Text sent as user agent. `{version}` stands for the real browser version.
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub timezone: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Template {
    pub id: &'static str,
    pub device: Device,
}

pub fn templates() -> Vec<Template> {
    let device = |category, width, height, pixel_ratio, touch, user_agent: &str| Device {
        category,
        width,
        height,
        pixel_ratio,
        touch,
        user_agent: user_agent.into(),
        language: String::new(),
        timezone: String::new(),
        notes: String::new(),
    };
    let android = |mobile: &str| {
        format!("Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{{version}}.0.0.0 {mobile}Safari/537.36")
    };
    vec![
        Template { id: "desktop", device: device(Category::Desktop, 1920, 1080, 1.0, false, "") },
        Template { id: "laptop", device: device(Category::Laptop, 1440, 900, 2.0, false, "") },
        Template { id: "tablet", device: device(Category::Tablet, 820, 1180, 2.0, true, &android("")) },
        Template { id: "mobile", device: device(Category::Mobile, 412, 915, 2.625, true, &android("Mobile ")) },
    ]
}

impl Device {
    /// Refuse values that no browser could apply.
    pub fn validate(&mut self) -> Result<()> {
        for text in [&mut self.user_agent, &mut self.language, &mut self.timezone, &mut self.notes] {
            *text = text.trim().to_owned();
        }
        if !(200..=7680).contains(&self.width) || !(200..=7680).contains(&self.height) {
            return Err(Error::invalid("the screen must be 200 to 7680 pixels wide and high"));
        }
        if !(0.5..=5.0).contains(&self.pixel_ratio) {
            return Err(Error::invalid("the pixel ratio must be 0.5 to 5"));
        }
        if self.user_agent.len() > 512 || self.user_agent.chars().any(char::is_control) {
            return Err(Error::invalid("the user agent is too long or has control characters"));
        }
        if self.language.len() > 35 || !self.language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(Error::invalid("the language must look like id-ID or en-US"));
        }
        if self.timezone.len() > 64 || !self.timezone.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c)) {
            return Err(Error::invalid("the time zone must look like Asia/Makassar"));
        }
        if self.notes.chars().count() > 500 {
            return Err(Error::invalid("the notes are too long"));
        }
        Ok(())
    }

    /// The user agent text for a browser of this version, or `None` to keep the real one.
    pub fn user_agent_for(&self, browser_version: Option<&str>) -> Option<String> {
        let major = browser_version.map_or("0", |version| version.split('.').next().unwrap_or("0"));
        (!self.user_agent.is_empty()).then(|| self.user_agent.replace("{version}", major))
    }

    /// Does the combination make sense, and can the installed browser apply it?
    /// `browser` is the version and whether it is of the Chromium family.
    pub fn check(&self, browser: Option<(&str, bool)>) -> Vec<Check> {
        let handheld = self.category.is_handheld();
        let mut checks = vec![match browser {
            Some((_, true)) => Check::new("engine", Outcome::Pass, "The installed browser can apply these settings"),
            Some((_, false)) => Check::new("engine", Outcome::Fail, "Device tests need a Chromium-family browser"),
            None => Check::new("engine", Outcome::Unknown, "No supported browser was found on this computer"),
        }
        .found(browser.map_or("", |(version, _)| version))
        .advise("Install Chrome, Edge, Chromium or Brave")];
        checks.push(if self.touch == handheld {
            Check::new("touch", Outcome::Pass, "Touch input fits the type of device")
        } else {
            Check::new("touch", Outcome::Warning, "Touch input is unusual for this type of device")
                .advise("Switch touch on for tablets and phones, and off for others")
        });
        let long_side = self.width.max(self.height);
        let usual = match self.category {
            Category::Desktop => 1024..=7680,
            Category::Laptop => 1024..=3840,
            Category::Tablet => 900..=1600,
            Category::Mobile => 480..=1100,
        };
        checks.push(
            if usual.contains(&long_side) {
                Check::new("screen", Outcome::Pass, "The screen size fits the type of device")
            } else {
                Check::new("screen", Outcome::Warning, "The screen size is unusual for this type of device")
                    .advise("Use CSS pixels, not the physical pixels of the panel")
            }
            .found(format!("{}x{}", self.width, self.height)),
        );
        checks.push(
            if !handheld || self.pixel_ratio >= 1.5 {
                Check::new("pixel_ratio", Outcome::Pass, "The pixel ratio fits the type of device")
            } else {
                Check::new(
                    "pixel_ratio",
                    Outcome::Warning,
                    "Tablets and phones usually have a pixel ratio of 1.5 or more",
                )
                .advise("Set a pixel ratio from 1.5 to 4")
            }
            .found(self.pixel_ratio.to_string()),
        );
        checks.push(self.check_user_agent(browser.map(|(version, _)| version)));
        checks.push(match (self.language.is_empty(), self.timezone.is_empty()) {
            (true, true) => Check::new("locale", Outcome::Pass, "Language and time zone stay those of the profile"),
            _ => Check::new("locale", Outcome::Pass, "Language and time zone have a valid form")
                .found([self.language.as_str(), self.timezone.as_str()].join(" ").trim()),
        });
        checks
    }

    fn check_user_agent(&self, version: Option<&str>) -> Check {
        let agent = &self.user_agent;
        if agent.is_empty() {
            return if self.category.is_handheld() {
                Check::new(
                    "user_agent",
                    Outcome::Warning,
                    "Without a user agent text, websites may send the desktop version",
                )
                .advise("Start from the tablet or phone template")
            } else {
                Check::new("user_agent", Outcome::Pass, "The real user agent of the browser is kept")
            };
        }
        let mobile = agent.contains("Mobile");
        if mobile != (self.category == Category::Mobile) {
            return Check::new("user_agent", Outcome::Warning, "The user agent text describes another type of device")
                .advise("Phones have the word Mobile in the text, other devices do not");
        }
        let written = agent.split("Chrome/").nth(1).and_then(|rest| rest.split('.').next());
        let installed = version.and_then(|version| version.split('.').next());
        match (written, installed) {
            (Some("{version}"), _) => Check::new(
                "user_agent",
                Outcome::Pass,
                "The user agent text follows the version of the installed browser",
            ),
            (Some(written), Some(installed)) if written != installed => Check::new(
                "user_agent",
                Outcome::Warning,
                "The user agent text names another version than the installed browser",
            )
            .found(format!("{written} / {installed}"))
            .advise("Write {version} instead of a fixed version number"),
            (Some(_), Some(_)) => {
                Check::new("user_agent", Outcome::Pass, "The user agent text names the installed browser version")
            }
            _ => Check::new("user_agent", Outcome::Unknown, "The user agent text has no Chrome version to compare"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_valid_and_consistent() {
        for mut template in templates() {
            template.device.validate().unwrap();
            let checks = template.device.check(Some(("150.0.1.2", true)));
            assert!(checks.iter().all(|c| c.outcome == Outcome::Pass), "{}: {checks:?}", template.id);
        }
    }

    #[test]
    fn odd_combinations_are_reported() {
        let mut phone = templates().remove(3).device;
        assert!(phone.user_agent_for(Some("150.0.1")).unwrap().contains("Chrome/150.0.0.0 Mobile"));
        phone.touch = false;
        phone.pixel_ratio = 1.0;
        phone.user_agent = "Chrome/99.0 Mobile".into();
        let warnings: Vec<_> = phone
            .check(Some(("150.0", true)))
            .into_iter()
            .filter(|c| c.outcome == Outcome::Warning)
            .inspect(|c| assert!(c.recommendation.is_some()))
            .map(|c| c.id)
            .collect();
        assert_eq!(warnings, ["touch", "pixel_ratio", "user_agent"]);
        assert_eq!(phone.check(Some(("1", false)))[0].outcome, Outcome::Fail);
        phone.width = 10;
        assert!(phone.validate().is_err());
    }
}
