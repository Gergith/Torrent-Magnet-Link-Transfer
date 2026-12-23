//! Updating from the project's GitHub releases.
//!
//! The app looks for a newer version now and then, and installs it only when
//! asked. Every update must be signed with the project's key, whose public half
//! is in tauri.conf.json.

use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Default)]
pub struct Found(Mutex<Option<Update>>);

#[derive(Serialize, Clone)]
pub struct UpdateStatus {
    current: String,
    available: Option<String>,
    /// False where another program looks after updates, such as a .deb.
    supported: bool,
}

/// On Linux only an AppImage can replace itself.
fn supported() -> bool {
    !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some()
}

pub fn available(app: &AppHandle) -> Option<String> {
    app.state::<Found>().0.lock().unwrap().as_ref().map(|u| u.version.clone())
}

pub fn status(app: &AppHandle) -> UpdateStatus {
    UpdateStatus { current: app.package_info().version.to_string(), available: available(app), supported: supported() }
}

pub async fn check(app: &AppHandle) -> anyhow::Result<()> {
    if !supported() {
        return Ok(());
    }
    let update = app.updater()?.check().await?;
    let before = available(app);
    *app.state::<Found>().0.lock().unwrap() = update;
    if available(app) != before {
        crate::refresh_tray_menu(app);
    }
    let _ = app.emit("update", status(app));
    Ok(())
}

pub async fn check_regularly(app: AppHandle) {
    tokio::time::sleep(FIRST_CHECK).await;
    loop {
        // Being offline is normal for a laptop, so this only goes to the log.
        if let Err(e) = check(&app).await {
            log::info!("update check: {e:#}");
        }
        tokio::time::sleep(CHECK_EVERY).await;
    }
}

/// Downloads, checks the signature, installs and restarts. The queue is on
/// disk, so nothing in it is lost.
pub async fn install(app: &AppHandle) -> anyhow::Result<()> {
    let update = app.state::<Found>().0.lock().unwrap().clone();
    let Some(update) = update else { anyhow::bail!("There is no update to install") };
    // On Windows this starts the installer and ends the app by itself.
    update.download_and_install(|_, _| {}, || {}).await?;
    app.restart();
}
