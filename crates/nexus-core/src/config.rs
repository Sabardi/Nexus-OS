//! Application configuration: defaults, then `config.toml`, then `NEXUS_*` variables.

use std::{
    net::IpAddr,
    path::{Path, PathBuf},
};

use serde::Deserialize;

use crate::{Error, Result};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub server: ServerConfig,
    pub security: SecurityConfig,
    pub network: NetworkConfig,
    pub logging: LoggingConfig,
    #[serde(skip)]
    pub data_dir: PathBuf,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    pub host: IpAddr,
    pub port: u16,
    /// Extra host names under which the dashboard may be opened.
    pub allowed_hosts: Vec<String>,
    pub tls_cert: Option<PathBuf>,
    pub tls_key: Option<PathBuf>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            host: IpAddr::from([127, 0, 0, 1]),
            port: 7870,
            allowed_hosts: Vec::new(),
            tls_cert: None,
            tls_key: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecurityConfig {
    pub session_hours: i64,
    pub max_failed_logins: i64,
    pub lockout_minutes: i64,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        Self { session_hours: 12, max_failed_logins: 5, lockout_minutes: 15 }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NetworkConfig {
    /// Ports that a proxy instance may never listen on. The RDP port found on
    /// the machine and the dashboard port are always added to this list.
    pub protected_ports: Vec<u16>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self { protected_ports: vec![22, 135, 139, 445, 3389, 5900, 5985, 5986] }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LoggingConfig {
    pub level: String,
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self { level: "info".into() }
    }
}

impl Config {
    pub fn load(data_dir: &Path) -> Result<Self> {
        let path = std::env::var_os("NEXUS_CONFIG").map_or_else(|| data_dir.join("config.toml"), PathBuf::from);
        let mut config = if path.exists() { Self::parse(&std::fs::read_to_string(&path)?)? } else { Self::default() };
        config.data_dir = data_dir.to_path_buf();
        config.apply_overrides(|name| std::env::var(name).ok())?;
        config.validate()?;
        Ok(config)
    }

    pub fn parse(text: &str) -> Result<Self> {
        toml::from_str(text).map_err(|e| Error::invalid(format!("config.toml: {}", e.message())))
    }

    fn apply_overrides(&mut self, get: impl Fn(&str) -> Option<String>) -> Result<()> {
        if let Some(host) = get("NEXUS_HOST") {
            self.server.host = host.parse().map_err(|_| Error::invalid("NEXUS_HOST must be an IP address"))?;
        }
        if let Some(port) = get("NEXUS_PORT") {
            self.server.port = port.parse().map_err(|_| Error::invalid("NEXUS_PORT must be a port number"))?;
        }
        if let Some(level) = get("NEXUS_LOG") {
            self.logging.level = level;
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if self.server.tls_cert.is_some() != self.server.tls_key.is_some() {
            return Err(Error::invalid("server.tls_cert and server.tls_key must be set together"));
        }
        if !self.server.host.is_loopback() && self.server.tls_cert.is_none() {
            return Err(Error::invalid(
                "refusing to listen beyond this computer without TLS; run `nexus tls-init` and set server.tls_cert and server.tls_key",
            ));
        }
        let security = &self.security;
        if security.session_hours < 1 || security.max_failed_logins < 1 || security.lockout_minutes < 1 {
            return Err(Error::invalid("values under [security] must be at least 1"));
        }
        Ok(())
    }

    pub fn tls(&self) -> Option<(&Path, &Path)> {
        Some((self.server.tls_cert.as_deref()?, self.server.tls_key.as_deref()?))
    }
}

/// Per-user data directory: never inside the repository, never a fixed path.
pub fn default_data_dir() -> Result<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let dir = if cfg!(windows) {
        var("LOCALAPPDATA").map(|p| p.join("NexusOS"))
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|p| p.join("Library/Application Support/NexusOS"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|p| p.join(".local/share"))).map(|p| p.join("nexus-os"))
    };
    dir.ok_or_else(|| Error::invalid("cannot find a data directory; pass --data-dir"))
}

/// Create a directory that only the current user can read (on Unix; on Windows
/// the per-user profile directory already carries that restriction).
pub fn create_private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_loopback_only() {
        let config = Config::parse("").unwrap();
        assert!(config.server.host.is_loopback());
        config.validate().unwrap();
    }

    #[test]
    fn rejects_remote_listener_without_tls() {
        let config = Config::parse("[server]\nhost = \"0.0.0.0\"").unwrap();
        assert!(config.validate().unwrap_err().message.contains("without TLS"));
    }

    #[test]
    fn rejects_unknown_keys_and_bad_overrides() {
        assert!(Config::parse("[server]\nprot = 1").is_err());
        let mut config = Config::default();
        assert!(config.apply_overrides(|n| (n == "NEXUS_PORT").then(|| "x".into())).is_err());
        config.apply_overrides(|n| (n == "NEXUS_PORT").then(|| "9000".into())).unwrap();
        assert_eq!(config.server.port, 9000);
    }

    #[test]
    fn example_config_parses() {
        let text = include_str!("../../../config/app.example.toml");
        Config::parse(text).unwrap().validate().unwrap();
    }
}
