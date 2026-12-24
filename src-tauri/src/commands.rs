//! What the window can ask for. Errors come back as text to show.

use crate::{defaults, notify, size, updates};
use linkrelay_core::{opener::split_options, App, Engine, Intake, Role, Snapshot};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_dialog::DialogExt;

type Eng<'a> = State<'a, Arc<Engine>>;
type Res<T = ()> = Result<T, String>;

fn text(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[tauri::command]
pub fn snapshot(engine: Eng) -> Snapshot {
    engine.snapshot()
}

#[tauri::command]
pub async fn set_role(engine: Eng<'_>, role: Role) -> Res {
    engine.set_role(role).map_err(text)?;
    if role == Role::Receiver {
        // The receiver must leave links to the real torrent app.
        if let Err(e) = defaults::unregister() {
            log::warn!("{e:#}");
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn set_name(engine: Eng<'_>, name: String) -> Res {
    engine.set_name(&name).map_err(text)
}

/// Pasted magnet links, one per line.
#[tauri::command]
pub async fn add_text(engine: Eng<'_>, text: String) -> Res {
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if !line.to_ascii_lowercase().starts_with("magnet:") {
            return Err("Paste a link that starts with magnet:".into());
        }
        engine.handle_os_argument(line).map_err(self::text)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn add_files(engine: Eng<'_>, paths: Vec<String>) -> Res {
    for path in paths {
        engine.handle_os_argument(&path).map_err(text)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn pick_torrents(app: AppHandle, engine: Eng<'_>) -> Res {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().add_filter("Torrent files", &["torrent"]).pick_files(move |f| {
        let _ = tx.send(f);
    });
    for file in rx.await.ok().flatten().unwrap_or_default() {
        let path = file.into_path().map_err(|e| e.to_string())?;
        engine.handle_os_argument(&path.to_string_lossy()).map_err(text)?;
    }
    Ok(())
}

#[tauri::command]
pub async fn delete(engine: Eng<'_>, ids: Vec<String>) -> Res {
    engine.delete(&ids).map_err(text)
}

#[tauri::command]
pub async fn retry(engine: Eng<'_>, id: String) -> Res {
    engine.retry(&id).map_err(text)
}

#[tauri::command]
pub async fn open_pairing(engine: Eng<'_>) -> Res<String> {
    engine.open_pairing().map_err(text)
}

#[tauri::command]
pub async fn close_pairing(engine: Eng<'_>) -> Res {
    engine.close_pairing();
    Ok(())
}

#[tauri::command]
pub async fn pair(engine: Eng<'_>, addrs: Vec<String>, code: String) -> Res {
    engine.pair(&addrs, &code).await.map_err(text)
}

#[tauri::command]
pub async fn unpair(engine: Eng<'_>, key: String) -> Res {
    engine.unpair(&key).map_err(text)
}

#[tauri::command]
pub async fn open_here(app: AppHandle, engine: Eng<'_>, id: String) -> Res {
    let snap = engine.snapshot();
    let Some(item) = snap.items.iter().find(|i| i.id == id) else { return Ok(()) };
    let (default_magnet, default_torrent) = defaults::status();
    let ours = if item.magnet.is_some() { default_magnet } else { default_torrent };
    // The default app would be us, and the link would go round in circles.
    if ours && snap.open_with.is_none() && !choose_app(&app, &engine).await? {
        return Ok(());
    }
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || engine.open_here(&id)).await.map_err(|e| e.to_string())?.map_err(text)
}

#[tauri::command]
pub async fn pick_app(app: AppHandle, engine: Eng<'_>) -> Res {
    choose_app(&app, &engine).await.map(drop)
}

/// Returns false if nothing was chosen.
async fn choose_app(app: &AppHandle, engine: &Engine) -> Res<bool> {
    let mut dialog = app.dialog().file().set_title("Choose your torrent app");
    if cfg!(windows) {
        dialog = dialog.add_filter("Programs", &["exe"]);
    } else if cfg!(target_os = "macos") {
        dialog = dialog.add_filter("Applications", &["app"]).set_directory("/Applications");
    } else {
        dialog = dialog.set_directory("/usr/bin");
    }
    let (tx, rx) = tokio::sync::oneshot::channel();
    dialog.pick_file(move |f| {
        let _ = tx.send(f);
    });
    let Some(file) = rx.await.ok().flatten() else { return Ok(false) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    // On macOS the program is inside the .app that was chosen.
    if std::env::current_exe().is_ok_and(|me| me.starts_with(&path)) {
        return Err("That's Torrent Link Relay itself. Choose your torrent app.".into());
    }
    let path = path.to_string_lossy().into_owned();
    // Options belong to one program, so they don't carry over to another.
    let options = engine.snapshot().open_with.filter(|a| a.path == path).map(|a| a.options).unwrap_or_default();
    engine.set_open_with(Some(App { path, options })).map_err(text)?;
    Ok(true)
}

#[tauri::command]
pub async fn set_app_options(engine: Eng<'_>, options: String) -> Res {
    let Some(app) = engine.snapshot().open_with else { return Err("Choose an app first".into()) };
    engine.set_open_with(Some(App { options: split_options(&options), ..app })).map_err(text)
}

#[tauri::command]
pub async fn clear_app(engine: Eng<'_>) -> Res {
    engine.set_open_with(None).map_err(text)
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle, engine: Eng<'_>) -> Res {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |f| {
        let _ = tx.send(f);
    });
    let Some(folder) = rx.await.ok().flatten() else { return Ok(()) };
    let folder: PathBuf = folder.into_path().map_err(|e| e.to_string())?;
    engine.set_save_folder(Some(folder)).map_err(text)
}

#[tauri::command]
pub async fn clear_folder(engine: Eng<'_>) -> Res {
    engine.set_save_folder(None).map_err(text)
}

#[derive(Serialize)]
pub struct SystemStatus {
    default_magnet: bool,
    default_torrent: bool,
    autostart: bool,
    notifications: bool,
    /// The user picked the window size.
    own_size: bool,
    os: &'static str,
}

#[tauri::command]
pub async fn system_status(app: AppHandle) -> SystemStatus {
    let (default_magnet, default_torrent) = defaults::status();
    SystemStatus {
        default_magnet,
        default_torrent,
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        notifications: app.state::<notify::Notifications>().on(),
        own_size: app.state::<size::WindowSize>().chosen(),
        os: std::env::consts::OS,
    }
}

/// Returns true when the user has to finish in the system's own settings.
#[tauri::command]
pub async fn make_default() -> Res<bool> {
    defaults::make_default().map_err(text)
}

#[tauri::command]
pub async fn set_autostart(app: AppHandle, on: bool) -> Res {
    let auto = app.autolaunch();
    let result = if on { auto.enable() } else { auto.disable() };
    result.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_status(app: AppHandle) -> updates::UpdateStatus {
    updates::status(&app)
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> Res<updates::UpdateStatus> {
    updates::check(&app).await.map_err(|e| format!("Couldn't check for updates: {e:#}"))?;
    Ok(updates::status(&app))
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> Res {
    updates::install(&app, false).await.map_err(|e| format!("Couldn't install the update: {e:#}"))
}

#[tauri::command]
pub async fn set_auto_update(app: AppHandle, on: bool) -> Res {
    updates::set_auto(&app, on).map_err(text)
}

#[tauri::command]
pub async fn page_height(window: WebviewWindow, height: f64) {
    size::page_changed(&window, height);
}

#[tauri::command]
pub async fn follow_page(window: WebviewWindow) {
    size::follow_page(&window);
}

#[tauri::command]
pub async fn wanted_page(app: AppHandle) -> Option<&'static str> {
    app.state::<crate::Wanted>().0.lock().unwrap().take()
}

#[tauri::command]
pub async fn open_project_page(app: AppHandle) -> Res {
    crate::open_project_page(&app).map_err(text)
}

#[tauri::command]
pub async fn set_notifications(app: AppHandle, on: bool) -> Res {
    app.state::<notify::Notifications>().set(on).map_err(|e| e.to_string())
}

/// Turning it on without a folder starts with Downloads, or asks if the system
/// doesn't say where that is.
#[tauri::command]
pub async fn set_intake(app: AppHandle, engine: Eng<'_>, mut intake: Intake) -> Res {
    if intake.on && intake.folder.is_none() {
        intake.folder = app.path().download_dir().ok().filter(|d| d.is_dir());
        if intake.folder.is_none() {
            let Some(chosen) = ask_for_folder(&app).await? else { return Ok(()) };
            intake.folder = Some(chosen);
        }
    }
    apply_intake(&engine, intake).await
}

#[tauri::command]
pub async fn pick_intake_folder(app: AppHandle, engine: Eng<'_>) -> Res {
    let Some(folder) = ask_for_folder(&app).await? else { return Ok(()) };
    let intake = Intake { folder: Some(folder), ..engine.snapshot().intake };
    apply_intake(&engine, intake).await
}

#[tauri::command]
pub async fn set_clear_after(engine: Eng<'_>, seconds: Option<u64>) -> Res {
    engine.set_clear_after(seconds).map_err(text)
}

async fn ask_for_folder(app: &AppHandle) -> Result<Option<std::path::PathBuf>, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |f| {
        let _ = tx.send(f);
    });
    rx.await.ok().flatten().map(|f| f.into_path()).transpose().map_err(|e| e.to_string())
}

/// Looking in the folder can wait for the system to ask the user's permission.
async fn apply_intake(engine: &Arc<Engine>, intake: Intake) -> Res {
    let engine = engine.clone();
    tauri::async_runtime::spawn_blocking(move || engine.set_intake(intake))
        .await
        .map_err(|e| e.to_string())?
        .map_err(text)
}

#[tauri::command]
pub async fn changelog() -> &'static str {
    include_str!("../../CHANGELOG.md")
}

#[tauri::command]
pub async fn seen_news(app: AppHandle) -> Res {
    updates::seen_news(&app).map_err(text)
}
