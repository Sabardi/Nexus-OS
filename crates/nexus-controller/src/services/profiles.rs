//! Running browser profiles, their gateways and their data folders.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use nexus_browser::{
    backup, detect,
    launch::{launch, LaunchSpec, RunningBrowser},
    BrowserKind,
};
use nexus_core::{
    config::create_private_dir,
    new_id, now,
    store::{
        self,
        environments::{Environment, RoutePolicy},
        profiles::{Profile, ProfileInput},
        proxies::ProxyKind,
    },
    Error, Result,
};
use nexus_lab::device::Device;
use nexus_net::{
    egress,
    proxy::{self, Accept, ProxyHandle, ProxyOptions, Route, StatsSnapshot, Upstream},
};
use serde::Serialize;

use super::{lock, App};

enum Slot {
    /// Reserved by an operation such as starting, stopping or a backup.
    Busy(&'static str),
    Running(Box<Running>),
}

struct Running {
    launch_id: String,
    browser: RunningBrowser,
    gateway: Option<ProxyHandle>,
    started_at: String,
    automated: bool,
    /// Name of the device settings during a device test.
    pub device: Option<String>,
}

#[derive(Default, Clone)]
pub struct ProfileRuntime(Arc<Mutex<HashMap<String, Slot>>>);

#[derive(Debug, Clone, Serialize)]
pub struct ProfileStatus {
    /// `stopped`, `running` or the name of the operation in progress.
    pub state: &'static str,
    pub pid: Option<u32>,
    pub browser: Option<BrowserKind>,
    pub automated: bool,
    /// Name of the device settings during a device test.
    pub device: Option<String>,
    pub started_at: Option<String>,
    pub gateway: Option<StatsSnapshot>,
}

/// Exclusive use of a profile while it is not running. Released on drop.
pub struct Reservation {
    runtime: ProfileRuntime,
    id: String,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut slots = lock(&self.runtime.0);
        if matches!(slots.get(&self.id), Some(Slot::Busy(_))) {
            slots.remove(&self.id);
        }
    }
}

impl ProfileRuntime {
    pub fn status(&self, id: &str) -> ProfileStatus {
        let mut status = ProfileStatus {
            state: "stopped",
            pid: None,
            browser: None,
            automated: false,
            device: None,
            started_at: None,
            gateway: None,
        };
        match lock(&self.0).get(id) {
            None => {}
            Some(Slot::Busy(operation)) => status.state = operation,
            Some(Slot::Running(running)) => {
                status.state = "running";
                status.pid = Some(running.browser.pid);
                status.browser = Some(running.browser.kind);
                status.automated = running.automated;
                status.device = running.device.clone();
                status.started_at = Some(running.started_at.clone());
                status.gateway = running.gateway.as_ref().map(ProxyHandle::stats);
            }
        }
        status
    }

    pub fn running(&self) -> Vec<(String, ProfileStatus)> {
        let ids: Vec<String> = lock(&self.0)
            .iter()
            .filter(|(_, slot)| matches!(slot, Slot::Running(_)))
            .map(|(id, _)| id.clone())
            .collect();
        ids.into_iter().map(|id| (id.clone(), self.status(&id))).collect()
    }

    pub fn reserve(&self, id: &str, operation: &'static str) -> Result<Reservation> {
        let mut slots = lock(&self.0);
        match slots.get(id) {
            Some(Slot::Running(_)) => return Err(Error::conflict("close the browser of this profile first")),
            Some(Slot::Busy(current)) => {
                return Err(Error::conflict(format!("this profile is busy ({current})")));
            }
            None => {}
        }
        slots.insert(id.to_owned(), Slot::Busy(operation));
        Ok(Reservation { runtime: self.clone(), id: id.to_owned() })
    }

    /// Close the browser. Its gateway stays up until it has exited.
    pub async fn stop(&self, id: &str) -> Result<()> {
        let running = {
            let mut slots = lock(&self.0);
            match slots.remove(id) {
                None => return Ok(()),
                Some(Slot::Busy(operation)) => {
                    slots.insert(id.to_owned(), Slot::Busy(operation));
                    return Err(Error::conflict(format!("this profile is busy ({operation})")));
                }
                Some(Slot::Running(running)) => {
                    slots.insert(id.to_owned(), Slot::Busy("stopping"));
                    running
                }
            }
        };
        let _reservation = Reservation { runtime: self.clone(), id: id.to_owned() };
        let Running { mut browser, gateway, .. } = *running;
        browser.stop().await;
        if let Some(gateway) = gateway {
            gateway.stop().await;
        }
        Ok(())
    }

    pub async fn stop_all(&self) {
        let ids: Vec<_> = self.running().into_iter().map(|(id, _)| id).collect();
        let tasks: Vec<_> = ids
            .into_iter()
            .map(|id| {
                let runtime = self.clone();
                tokio::spawn(async move { runtime.stop(&id).await })
            })
            .collect();
        for task in tasks {
            let _ = task.await;
        }
    }

    /// Resolves when the browser of a profile is not running.
    pub async fn until_closed(&self, id: &str) {
        let exited = match lock(&self.0).get(id) {
            Some(Slot::Running(running)) => Some(running.browser.exited()),
            _ => None,
        };
        if let Some(mut exited) = exited {
            let _ = exited.wait_for(|done| *done).await;
        }
    }

    /// Free the slot when the user closes the browser window.
    fn watch_exit(&self, id: String, launch_id: String, mut exited: tokio::sync::watch::Receiver<bool>) {
        let runtime = self.clone();
        tokio::spawn(async move {
            let _ = exited.wait_for(|done| *done).await;
            let mut slots = lock(&runtime.0);
            if matches!(slots.get(&id), Some(Slot::Running(running)) if running.launch_id == launch_id) {
                slots.remove(&id);
                tracing::info!("browser of profile {id} was closed");
            }
        });
    }
}

#[derive(Serialize)]
pub struct BackupFile {
    pub file: String,
    pub size: u64,
}

/// How to start a browser. The default is a normal window.
#[derive(Default)]
pub struct Start {
    /// Open an automation port.
    pub automated: bool,
    pub headless: bool,
    /// Page to open instead of the profile's start page.
    pub open: Option<String>,
    /// Name and settings of a device to emulate, for tests.
    pub device: Option<(String, Device)>,
}

/// Most profiles that can be created in one step.
const MAX_BULK: usize = 200;

impl App {
    pub fn profile_dir(&self, id: &str) -> PathBuf {
        self.dir("profiles").join(id)
    }

    fn backup_dir(&self, id: &str) -> PathBuf {
        self.dir("backups").join("profiles").join(id)
    }

    /// The proxies a profile may use, in order. `None` means a direct connection
    /// that the user chose. A profile's own proxy always wins, even in a direct
    /// environment, so setting one can only make routing stricter.
    pub(super) fn route(&self, environment: &Environment, profile: &Profile) -> Result<Option<Vec<Upstream>>> {
        if environment.policy == RoutePolicy::ManualDirect && profile.proxy_id.is_none() {
            return Ok(None);
        }
        let first = profile.proxy_id.as_ref().or(environment.proxy_id.as_ref());
        let failover =
            environment.failover_proxy_id.as_ref().filter(|_| environment.policy == RoutePolicy::ApprovedFailover);
        let mut upstreams = Vec::new();
        for id in first.into_iter().chain(failover) {
            upstreams.push(self.upstream(&store::proxies::get(&self.db, id)?)?);
        }
        if upstreams.is_empty() {
            return Err(Error::invalid("this environment needs a proxy, but none is assigned"));
        }
        Ok(Some(upstreams))
    }

    /// At least one allowed proxy must work before the browser opens.
    async fn preflight(&self, upstreams: &[Upstream]) -> Result<()> {
        let echo_url = self.settings()?.egress_echo_url;
        let mut problems = Vec::new();
        for upstream in upstreams {
            match egress::preflight(upstream, &echo_url, Duration::from_secs(10)).await {
                Ok(()) => return Ok(()),
                Err(problem) => problems.push(problem),
            }
        }
        Err(Error::conflict(format!(
            "not started, because the policy requires a working proxy: {}",
            problems.join("; ")
        )))
    }

    pub async fn start_profile(&self, id: &str, start: Start) -> Result<Option<String>> {
        let Start { automated, headless, open, device } = start;
        // Device settings are applied over the automation port.
        let automated = automated || device.is_some();
        let mut profile = store::profiles::get(&self.db, id)?;
        let environment = store::environments::get(&self.db, &profile.environment_id)?;
        let reservation = self.profiles.reserve(id, "starting")?;
        let route = self.route(&environment, &profile)?;
        let gateway = match route {
            None => None,
            Some(upstreams) => {
                if environment.policy != RoutePolicy::FailClosed {
                    self.preflight(&upstreams).await?;
                }
                Some(
                    proxy::start(ProxyOptions {
                        name: format!("gateway of {}", profile.name),
                        listen: ([127, 0, 0, 1], 0).into(),
                        accept: Accept::Http,
                        auth: None,
                        tls: None,
                        route: Route::Upstreams(upstreams),
                        max_connections: 1024,
                        connect_timeout: Duration::from_secs(30),
                        idle_timeout: Duration::from_secs(600),
                    })
                    .await?,
                )
            }
        };
        let custom_path = self.settings()?.browser_path;
        let browsers = tokio::task::spawn_blocking(move || detect::installed(&custom_path))
            .await
            .map_err(|_| Error::internal("browser detection failed"))?;
        let browser = detect::choose(&browsers, profile.settings.browser)?;
        if let Some(url) = open {
            profile.settings.start_url = url;
        }
        create_private_dir(&self.dir("profiles"))?;
        let dir = self.profile_dir(id);
        create_private_dir(&dir)?;
        let running = launch(LaunchSpec {
            browser: &browser,
            data_dir: &dir.join("data"),
            downloads_dir: &dir.join("downloads"),
            settings: &profile.settings,
            gateway: gateway.as_ref().map(ProxyHandle::address),
            automation: automated,
            headless,
        })
        .await?;
        let devtools = running.devtools.clone();
        if let (Some((_, device)), Some(devtools)) = (&device, &devtools) {
            let url = Some(profile.settings.start_url.clone()).filter(|url| !url.is_empty());
            let url = url.unwrap_or_else(|| "about:blank".into());
            self.emulate(devtools.clone(), device, browser.version.as_deref(), url);
        }
        let (launch_id, exited) = (new_id(), running.exited());
        lock(&self.profiles.0).insert(
            id.to_owned(),
            Slot::Running(Box::new(Running {
                launch_id: launch_id.clone(),
                browser: running,
                gateway,
                started_at: now(),
                automated,
                device: device.map(|(name, _)| name),
            })),
        );
        drop(reservation);
        self.profiles.watch_exit(id.to_owned(), launch_id, exited);
        store::profiles::touch(&self.db, id)?;
        tracing::info!("profile {} started with {:?}", profile.name, browser.kind);
        Ok(devtools)
    }

    pub async fn clone_profile(
        &self,
        id: &str,
        name: &str,
        environment_id: Option<&str>,
        copy_data: bool,
    ) -> Result<Profile> {
        let source = store::profiles::get(&self.db, id)?;
        let input = ProfileInput {
            environment_id: environment_id.unwrap_or(&source.environment_id).to_owned(),
            name: name.to_owned(),
            proxy_id: source.proxy_id,
            settings: source.settings,
            notes: source.notes,
            tags: source.tags,
            device_id: source.device_id,
        };
        self.create_profile(input, copy_data.then_some(id)).await
    }

    /// Create a profile, optionally with a copy of the browser data of another
    /// one: logins, cookies and extensions.
    pub async fn create_profile(&self, mut input: ProfileInput, copy_from: Option<&str>) -> Result<Profile> {
        input.validate()?;
        let reservation = copy_from.map(|id| self.profiles.reserve(id, "copying")).transpose()?;
        let created = store::profiles::create(&self.db, &input)?;
        if let Some(from) = copy_from {
            let (from, to) = (self.profile_dir(from).join("data"), self.profile_dir(&created.id));
            let copied = blocking(move || {
                create_private_dir(&to)?;
                backup::copy_profile(&from, &to.join("data"))
            })
            .await;
            if let Err(error) = copied {
                self.remove_profile_data(&created.id, true)?;
                store::profiles::delete(&self.db, &created.id)?;
                return Err(error);
            }
        }
        drop(reservation);
        Ok(created)
    }

    /// Create `count` numbered profiles, or none if one of them fails.
    pub async fn create_profiles(
        &self,
        input: &ProfileInput,
        count: usize,
        copy_from: Option<&str>,
    ) -> Result<Vec<Profile>> {
        if !(1..=MAX_BULK).contains(&count) {
            return Err(Error::invalid(format!("create 1 to {MAX_BULK} profiles at once")));
        }
        if let Some(id) = copy_from {
            store::profiles::get(&self.db, id)?;
        }
        // Continue the numbering of an earlier batch.
        let prefix = format!("{} ", input.name.trim());
        let last = store::profiles::list(&self.db, Some(&input.environment_id))?
            .iter()
            .filter_map(|profile| profile.name.strip_prefix(&prefix)?.parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        let mut created: Vec<Profile> = Vec::with_capacity(count);
        for number in 1..=count {
            let name = if count == 1 { input.name.clone() } else { format!("{prefix}{}", last + number) };
            match self.create_profile(ProfileInput { name, ..input.clone() }, copy_from).await {
                Ok(profile) => created.push(profile),
                Err(error) => {
                    for profile in &created {
                        self.delete_profile(&profile.id, true)?;
                    }
                    return Err(error);
                }
            }
        }
        Ok(created)
    }

    /// Delete a profile. Its data moves to the trash folder unless `purge` is set.
    pub fn delete_profile(&self, id: &str, purge: bool) -> Result<()> {
        store::profiles::get(&self.db, id)?;
        let _reservation = self.profiles.reserve(id, "deleting")?;
        self.remove_profile_data(id, purge)?;
        store::profiles::delete(&self.db, id)
    }

    fn remove_profile_data(&self, id: &str, purge: bool) -> Result<()> {
        let dir = self.profile_dir(id);
        if !dir.exists() {
            return Ok(());
        }
        if purge {
            std::fs::remove_dir_all(dir)?;
        } else {
            let trash = self.dir("trash");
            create_private_dir(&trash)?;
            std::fs::rename(dir, trash.join(id))?;
        }
        Ok(())
    }

    pub fn delete_environment(&self, id: &str, purge: bool) -> Result<()> {
        store::environments::get(&self.db, id)?;
        let profiles = store::profiles::list(&self.db, Some(id))?;
        // Reserve everything first, so that a running profile stops the deletion before it begins.
        let _reservations =
            profiles.iter().map(|p| self.profiles.reserve(&p.id, "deleting")).collect::<Result<Vec<_>>>()?;
        for profile in &profiles {
            self.remove_profile_data(&profile.id, purge)?;
        }
        store::environments::delete(&self.db, id)
    }

    pub async fn backup_profile(&self, id: &str) -> Result<BackupFile> {
        store::profiles::get(&self.db, id)?;
        let source = self.profile_dir(id).join("data");
        if !source.exists() {
            return Err(Error::conflict("this profile has no data yet; start it once first"));
        }
        let _reservation = self.profiles.reserve(id, "backing up")?;
        let (dir, key) = (self.backup_dir(id), self.secrets.file_key());
        create_private_dir(&dir)?;
        let file = format!("{}.nxbak", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f"));
        let target = dir.join(&file);
        let size = blocking(move || backup::create(&source, &target, &key)).await?;
        Ok(BackupFile { file, size })
    }

    pub fn backups(&self, id: &str) -> Result<Vec<BackupFile>> {
        store::profiles::get(&self.db, id)?;
        let entries = match std::fs::read_dir(self.backup_dir(id)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry?;
            let file = entry.file_name().to_string_lossy().into_owned();
            if file.ends_with(".nxbak") {
                files.push(BackupFile { size: entry.metadata()?.len(), file });
            }
        }
        files.sort_by(|a, b| b.file.cmp(&a.file));
        Ok(files)
    }

    pub async fn restore_profile(&self, id: &str, file: &str) -> Result<()> {
        // Only names from our own listing are accepted, so no path can be smuggled in.
        if !self.backups(id)?.iter().any(|backup| backup.file == file) {
            return Err(Error::not_found("backup"));
        }
        let _reservation = self.profiles.reserve(id, "restoring")?;
        let (source, key) = (self.backup_dir(id).join(file), self.secrets.file_key());
        let dir = self.profile_dir(id);
        create_private_dir(&self.dir("profiles"))?;
        create_private_dir(&dir)?;
        blocking(move || backup::restore(&source, &dir.join("data"), &key)).await
    }

    /// Problems that would keep an environment from working, in plain words.
    pub fn environment_problems(&self, environment: &Environment) -> Result<Vec<String>> {
        let mut problems = Vec::new();
        let profiles = store::profiles::list(&self.db, Some(&environment.id))?;
        let mut ids: Vec<_> = environment.proxy_id.iter().chain(&environment.failover_proxy_id).cloned().collect();
        ids.extend(profiles.iter().filter_map(|profile| profile.proxy_id.clone()));
        ids.sort();
        ids.dedup();
        for id in ids {
            let proxy = store::proxies::get(&self.db, &id)?;
            if proxy.kind == ProxyKind::Local && !self.proxies.is_running(&id) {
                problems.push(format!("Proxy {} is not running", proxy.name));
            }
            if proxy.last_check.as_ref().is_some_and(|check| check["ok"] == false) {
                problems.push(format!("Proxy {} failed its last test", proxy.name));
            }
        }
        for profile in &profiles {
            let status = self.profiles.status(&profile.id);
            // One website that does not answer is not a problem of the route.
            let error = status.gateway.and_then(|gateway| gateway.last_error);
            if let Some(error) = error.filter(|error| error.starts_with("proxy ")) {
                problems.push(format!("{}: {error}", profile.name));
            }
        }
        if profiles.is_empty() {
            problems.push("There is no browser profile in this environment".into());
        }
        Ok(problems)
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(|_| Error::internal("a file operation failed"))?
}
