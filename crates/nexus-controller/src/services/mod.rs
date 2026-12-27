//! Application state and the services that act on it.

pub mod automation;
pub mod lab;
pub mod membership;
pub mod monitor;
pub mod network;
pub mod nodes;
pub mod profiles;
pub mod proxies;
pub mod share;
pub mod sign_in;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use nexus_core::{
    audit::{self, Outcome},
    auth::{Accounts, User},
    config::Config,
    db::Db,
    logging::LogBuffer,
    secrets::{random_token, SecretStore},
    store::{self, settings::AppSettings},
    Result,
};
use tokio_util::sync::CancellationToken;

pub struct App {
    pub config: Config,
    pub db: Db,
    pub logs: LogBuffer,
    pub secrets: SecretStore,
    pub accounts: Accounts,
    pub monitor: monitor::Monitor,
    pub profiles: profiles::ProfileRuntime,
    pub proxies: proxies::ProxyRuntime,
    pub automation: automation::AutomationRuntime,
    pub nodes: nodes::NodeSecurity,
    pub membership: membership::Membership,
    setup_token: Mutex<Option<String>>,
    shutdown: CancellationToken,
}

/// Lock that ignores poisoning: the guarded maps are valid after every step.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    pub fn new(config: Config, db: Db, logs: LogBuffer) -> Result<Arc<Self>> {
        let secrets = SecretStore::open(db.clone(), &config.data_dir)?;
        let accounts = Accounts::new(db.clone(), config.security.clone());
        let setup_token = (!accounts.has_users()?).then(random_token);
        Ok(Arc::new(Self {
            nodes: nodes::NodeSecurity::open(&secrets)?,
            membership: membership::Membership::default(),
            monitor: monitor::Monitor::default(),
            profiles: profiles::ProfileRuntime::default(),
            proxies: proxies::ProxyRuntime::default(),
            automation: automation::AutomationRuntime::default(),
            setup_token: Mutex::new(setup_token),
            shutdown: CancellationToken::new(),
            accounts,
            secrets,
            logs,
            db,
            config,
        }))
    }

    pub fn setup_token(&self) -> Option<String> {
        lock(&self.setup_token).clone()
    }

    pub fn finish_setup(&self) {
        *lock(&self.setup_token) = None;
    }

    pub fn settings(&self) -> Result<AppSettings> {
        store::settings::load(&self.db)
    }

    pub fn dir(&self, name: &str) -> PathBuf {
        self.config.data_dir.join(name)
    }

    /// Write an audit entry for a finished action and pass its result on.
    pub fn audited<T>(&self, actor: &str, action: &str, target: &str, result: Result<T>) -> Result<T> {
        let (outcome, detail) = match &result {
            Ok(_) => (Outcome::Success, ""),
            Err(error) => (Outcome::Failure, error.message.as_str()),
        };
        audit::record(&self.db, actor, action, target, outcome, detail)?;
        result
    }

    pub fn audit_denied(&self, user: &User, action: &str) -> Result<()> {
        audit::record(&self.db, &user.username, action, "", Outcome::Denied, user.role.as_str())
    }

    /// Alert shown in the dashboard. Failing to store one must not break the caller.
    pub fn notify(&self, severity: &str, source: &str, message: &str) {
        if let Err(error) = store::notifications::push(&self.db, severity, source, message) {
            tracing::error!("could not store a notification: {error}");
        }
    }

    pub async fn start_background(self: &Arc<Self>) {
        match store::automation::close_interrupted(&self.db) {
            Ok(0) => {}
            Ok(count) => tracing::warn!("{count} automation run(s) were interrupted by the last stop"),
            Err(error) => tracing::error!("could not close interrupted runs: {error}"),
        }
        self.start_saved_proxies().await;
        self.start_agent();
        tokio::spawn(self.clone().monitor_loop());
        tokio::spawn(self.clone().scheduler_loop());
    }

    pub async fn stop_all(&self) {
        self.shutdown.cancel();
        self.automation.cancel_all();
        self.profiles.stop_all().await;
        self.proxies.stop_all().await;
    }
}
