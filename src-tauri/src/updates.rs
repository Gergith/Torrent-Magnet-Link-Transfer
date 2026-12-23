//! Updating from the project's GitHub releases.
//!
//! The app looks for a newer version now and then. It installs one when asked,
//! or by itself if that's turned on and nobody is using it. Every update must be signed with the project's key, whose public half
//! is in tauri.conf.json.

use linkrelay_core::{Engine, Role, Status};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// How often to see whether nobody is using the app, so an update can go in.
const LOOK_EVERY: Duration = Duration::from_secs(10);

pub struct Updates {
    file: PathBuf,
    saved: Mutex<Saved>,
    found: Mutex<Option<Update>>,
    installing: AtomicBool,
    /// Didn't install by itself, so it waits for the user. Otherwise the app
    /// could restart over and over.
    failed: Mutex<Option<String>>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    auto: bool,
    #[serde(default)]
    started: Option<Started>,
    /// The version whose news the user has seen, or was new to the app with.
    #[serde(default)]
    news_seen: Option<String>,
}

/// Written just before installing, for the new version to read.
#[derive(Clone, Serialize, Deserialize)]
struct Started {
    version: String,
    window: bool,
    auto: bool,
}

/// How to come back after an update.
pub struct Return {
    /// The new version is running, so the update worked.
    pub installed: bool,
    pub window: bool,
    pub focus: bool,
}

impl Updates {
    pub fn load(file: PathBuf, current: &str, first_start: bool) -> (Updates, Option<Return>) {
        let mut saved: Saved =
            std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let started = saved.started.take();
        let new_here = first_start && saved.news_seen.is_none();
        if new_here {
            saved.news_seen = Some(current.into());
        }
        let failed = started.as_ref().filter(|s| s.version != current).map(|s| s.version.clone());
        let updates = Updates {
            file,
            saved: Mutex::new(saved),
            found: Mutex::default(),
            installing: AtomicBool::new(false),
            failed: Mutex::new(failed),
        };
        if started.is_some() || new_here {
            if let Err(e) = updates.change(|_| {}) {
                log::warn!("{e:#}");
            }
        }
        (updates, started.map(|s| Return { installed: s.version == current, window: s.window, focus: !s.auto }))
    }

    fn change(&self, f: impl FnOnce(&mut Saved)) -> anyhow::Result<()> {
        let mut saved = self.saved.lock().unwrap();
        let mut new = saved.clone();
        f(&mut new);
        std::fs::write(&self.file, serde_json::to_vec(&new)?)?;
        *saved = new;
        Ok(())
    }
}

#[derive(Serialize, Clone)]
pub struct UpdateStatus {
    current: String,
    available: Option<String>,
    /// False where another program looks after updates, such as a .deb.
    supported: bool,
    auto: bool,
    installing: bool,
    /// This version's news hasn't been looked at yet.
    news: bool,
}

/// On Linux only an AppImage can replace itself.
fn supported() -> bool {
    !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some()
}

pub fn available(app: &AppHandle) -> Option<String> {
    app.state::<Updates>().found.lock().unwrap().as_ref().map(|u| u.version.clone())
}

pub fn status(app: &AppHandle) -> UpdateStatus {
    let updates = app.state::<Updates>();
    let current = app.package_info().version.to_string();
    let (auto, news) = {
        let saved = updates.saved.lock().unwrap();
        (saved.auto, saved.news_seen.as_ref() != Some(&current))
    };
    UpdateStatus {
        news,
        current,
        available: available(app),
        supported: supported(),
        auto,
        installing: updates.installing.load(Ordering::Relaxed),
    }
}

pub fn set_auto(app: &AppHandle, on: bool) -> anyhow::Result<()> {
    app.state::<Updates>().change(|s| s.auto = on)?;
    let _ = app.emit("update", status(app));
    Ok(())
}

pub fn seen_news(app: &AppHandle) -> anyhow::Result<()> {
    let current = app.package_info().version.to_string();
    app.state::<Updates>().change(|s| s.news_seen = Some(current))?;
    let _ = app.emit("update", status(app));
    Ok(())
}

pub async fn check(app: &AppHandle) -> anyhow::Result<()> {
    if !supported() {
        return Ok(());
    }
    let update = app.updater()?.check().await?;
    let before = available(app);
    *app.state::<Updates>().found.lock().unwrap() = update;
    if available(app) != before {
        crate::refresh_tray_menu(app);
    }
    let _ = app.emit("update", status(app));
    Ok(())
}

pub async fn check_regularly(app: AppHandle) {
    tokio::time::sleep(FIRST_CHECK).await;
    let mut last: Option<Instant> = None;
    loop {
        if last.is_none_or(|t| t.elapsed() >= CHECK_EVERY) {
            last = Some(Instant::now());
            // Being offline is normal for a laptop, so this only goes to the log.
            if let Err(e) = check(&app).await {
                log::info!("update check: {e:#}");
            }
        }
        if let Some(version) = due(&app) {
            if let Err(e) = install(&app, true).await {
                log::warn!("automatic update: {e:#}");
                *app.state::<Updates>().failed.lock().unwrap() = Some(version);
            }
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// The version to install by itself now, if any.
fn due(app: &AppHandle) -> Option<String> {
    let updates = app.state::<Updates>();
    if !updates.saved.lock().unwrap().auto {
        return None;
    }
    let version = available(app)?;
    if updates.failed.lock().unwrap().as_ref() == Some(&version) {
        return None;
    }
    let in_use = app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false));
    let now = app.state::<Arc<Engine>>().snapshot();
    let busy = now.pairing_code.is_some()
        || now
            .items
            .iter()
            .any(|i| i.status == Status::Sending || (i.status == Status::Received && now.role == Role::Receiver));
    (!in_use && !busy).then_some(version)
}

/// Downloads, checks the signature, installs and restarts. The queue is on
/// disk, so nothing in it is lost.
pub async fn install(app: &AppHandle, auto: bool) -> anyhow::Result<()> {
    let updates = app.state::<Updates>();
    let update = updates.found.lock().unwrap().clone();
    let Some(update) = update else { anyhow::bail!("There is no update to install") };
    if updates.installing.swap(true, Ordering::Relaxed) {
        return Ok(());
    }
    let _ = app.emit("update", status(app));
    let result = async {
        let bytes = update.download(|_, _| {}, || {}).await?;
        let window = app.get_webview_window("main").is_some();
        updates.change(|s| s.started = Some(Started { version: update.version.clone(), window, auto }))?;
        // On Windows this starts the installer and ends the app by itself.
        update.install(bytes)?;
        anyhow::Ok(())
    }
    .await;
    if result.is_ok() {
        app.restart();
    }
    updates.installing.store(false, Ordering::Relaxed);
    let _ = updates.change(|s| s.started = None);
    let _ = app.emit("update", status(app));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_the_setting_and_how_to_come_back() {
        let file = std::env::temp_dir().join(format!("link-relay-updates-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let (updates, back) = Updates::load(file.clone(), "1.0.0", false);
        assert!(back.is_none() && !updates.saved.lock().unwrap().auto, "off until asked for");
        let start = |s: &mut Saved| {
            s.auto = true;
            s.started = Some(Started { version: "1.1.0".into(), window: false, auto: true });
        };
        updates.change(start).unwrap();

        // Installed: comes back without a window, once.
        let (updates, back) = Updates::load(file.clone(), "1.1.0", false);
        assert!(back.is_some_and(|b| !b.window && !b.focus));
        assert!(updates.saved.lock().unwrap().auto && updates.failed.lock().unwrap().is_none());
        let (updates, back) = Updates::load(file.clone(), "1.1.0", false);
        assert!(back.is_none());

        // Still the old version afterwards: not tried again by itself.
        updates.change(start).unwrap();
        let (updates, _) = Updates::load(file.clone(), "1.0.0", false);
        assert_eq!(updates.failed.lock().unwrap().as_deref(), Some("1.1.0"));
        std::fs::remove_file(&file).unwrap();

        // Someone new to the app isn't told what's new.
        let (updates, _) = Updates::load(file.clone(), "1.0.0", true);
        assert_eq!(updates.saved.lock().unwrap().news_seen.as_deref(), Some("1.0.0"));
        std::fs::remove_file(&file).unwrap();
    }
}
