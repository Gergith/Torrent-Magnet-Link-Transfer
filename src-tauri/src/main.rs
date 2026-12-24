#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod defaults;
mod notify;
mod renamed;
mod size;
mod updates;

use linkrelay_core::{engine::DEFAULT_PORT, link::looks_like_link, DefaultAppOpener, Engine, Role};
use linkrelay_core::{App, OpenTarget, Opener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;

const HIDDEN: &str = "--hidden";
const PROJECT_PAGE: &str = "https://github.com/Gergith/Torrent-Magnet-Link-Transfer";

/// Opens links like the core does, but deletes files to the Trash.
struct Desktop;

impl Opener for Desktop {
    fn open(&self, target: OpenTarget<'_>, app: Option<&App>) -> anyhow::Result<()> {
        DefaultAppOpener.open(target, app)
    }

    fn discard(&self, file: &Path) -> anyhow::Result<()> {
        #[allow(unused_mut)]
        let mut trash = trash::TrashContext::default();
        // The other way asks for permission to control Finder.
        #[cfg(target_os = "macos")]
        {
            use trash::macos::{DeleteMethod, TrashContextExtMacos};
            trash.set_delete_method(DeleteMethod::NsFileManager);
        }
        Ok(trash.delete(file)?)
    }
}

/// The page to show when the window opens, if not the main one.
#[derive(Default)]
struct Wanted(Mutex<Option<&'static str>>);

/// Links that arrived while the app was still starting.
#[derive(Default)]
struct Early {
    links: Mutex<Vec<String>>,
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    #[cfg(target_os = "macos")]
    renamed::rename_app_folder();

    let app = tauri::Builder::default()
        // Must come first: a second start hands its link to the running app and exits.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            if !receive_args(app, args.into_iter().skip(1), Path::new(&cwd)) {
                show_window(app);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![HIDDEN])))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Early::default())
        .manage(Wanted::default())
        .invoke_handler(tauri::generate_handler![
            commands::snapshot,
            commands::set_role,
            commands::set_name,
            commands::add_text,
            commands::add_files,
            commands::pick_torrents,
            commands::delete,
            commands::retry,
            commands::open_pairing,
            commands::close_pairing,
            commands::pair,
            commands::unpair,
            commands::open_here,
            commands::pick_app,
            commands::set_app_options,
            commands::clear_app,
            commands::pick_folder,
            commands::clear_folder,
            commands::system_status,
            commands::make_default,
            commands::set_autostart,
            commands::update_status,
            commands::check_update,
            commands::install_update,
            commands::set_auto_update,
            commands::page_height,
            commands::follow_page,
            commands::wanted_page,
            commands::open_project_page,
            commands::set_notifications,
            commands::set_intake,
            commands::pick_intake_folder,
            commands::set_clear_after,
            commands::changelog,
            commands::seen_news,
        ])
        .setup(|app| Ok(setup(app.handle())?))
        .build(tauri::generate_context!())
        .expect("Torrent Link Relay couldn't start");

    app.run(|_app, event| match event {
        // Closing the window leaves the app working in the tray.
        RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
        // macOS delivers clicked links and files as events, not arguments.
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            for url in urls {
                receive(_app, url.as_str());
            }
        }
        RunEvent::WindowEvent { event: tauri::WindowEvent::Destroyed, .. } => set_in_app_switcher(_app, false),
        RunEvent::WindowEvent { label, event: tauri::WindowEvent::Resized(size), .. } => {
            if let Some(window) = _app.get_webview_window(&label) {
                size::resized(&window, size.to_logical(window.scale_factor().unwrap_or(1.0)));
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => show_window(_app),
        _ => {}
    });
}

fn setup(app: &AppHandle) -> anyhow::Result<()> {
    // Clicking a link shouldn't pull focus from the browser.
    set_in_app_switcher(app, false);

    let dir = match std::env::var_os("TORRENT_LINK_RELAY_DATA_DIR") {
        Some(d) => PathBuf::from(d),
        None => app.path().app_data_dir()?,
    };
    let engine = Engine::new(&dir, &computer_name(), DEFAULT_PORT, Box::new(Desktop))?;
    app.manage(engine.clone());
    app.manage(notify::Notifications::load(dir.join("notifications-off")));
    let current = app.package_info().version.to_string();
    let (updates, updated) = updates::Updates::load(dir.join("updates.json"), &current, engine.role() == Role::Unset);
    app.manage(updates);
    app.manage(size::WindowSize::load(dir.join("window.json")));

    let cwd = std::env::current_dir().unwrap_or_default();
    let mut got_link = receive_args(app, std::env::args().skip(1), &cwd);
    let early: Vec<String> = std::mem::take(&mut *app.state::<Early>().links.lock().unwrap());
    for link in early {
        receive(app, &link);
        got_link = true;
    }

    renamed::move_autostart(app);
    #[cfg(target_os = "linux")]
    if engine.role() == Role::Sender {
        defaults::refresh();
    }
    #[cfg(windows)]
    defaults::refresh();

    build_tray(app)?;

    let runner = engine.clone();
    tauri::async_runtime::spawn(async move { runner.start() });
    tauri::async_runtime::spawn(updates::check_regularly(app.clone()));
    tauri::async_runtime::spawn(forward_changes(app.clone(), engine.clone()));

    let hidden = std::env::args().any(|a| a == HIDDEN);
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        // On macOS the link that started us arrives a moment after launch.
        if cfg!(target_os = "macos") {
            tokio::time::sleep(Duration::from_millis(700)).await;
            got_link |= engine.snapshot().items.iter().any(|i| i.created_at + 5000 > linkrelay_core::store::now_ms());
        }
        let ready = !engine.snapshot().peers.is_empty();
        match updated {
            Some(back) if ready && !back.window => {
                if back.installed {
                    notify::show(
                        &handle,
                        &format!("Torrent Link Relay is now version {current}"),
                        "See what's new in Settings.",
                    );
                }
            }
            Some(back) => open_window(&handle, back.focus),
            None if ready && (hidden || got_link) => {}
            None => show_window(&handle),
        }
    });
    Ok(())
}

/// Returns whether there was anything to receive.
fn receive_args(app: &AppHandle, args: impl Iterator<Item = String>, cwd: &Path) -> bool {
    let mut any = false;
    for arg in args {
        let is_url = arg.contains("://") || arg.to_ascii_lowercase().starts_with("magnet:");
        if looks_like_link(&arg) {
            any = true;
            if is_url {
                receive(app, &arg);
            } else {
                receive(app, &cwd.join(arg).to_string_lossy());
            }
        }
    }
    any
}

fn receive(app: &AppHandle, link: &str) {
    let Some(engine) = app.try_state::<Arc<Engine>>() else {
        app.state::<Early>().links.lock().unwrap().push(link.to_string());
        return;
    };
    if let Err(e) = engine.handle_os_argument(link) {
        log::warn!("{e:#}");
        // The click would otherwise vanish without a trace.
        show_notice(app, format!("{e:#}"));
    }
}

/// Opens the window with a message in it.
fn show_notice(app: &AppHandle, message: String) {
    show_window(app);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(800)).await;
        let _ = app.emit("notice", message);
    });
}

/// The tray and window pictures: into the monitor when sending, out of it when
/// receiving. The tray's is a simpler drawing that stays clear when tiny.
fn icons(role: Role) -> (Image<'static>, Image<'static>) {
    let (tiny, full) = match role {
        Role::Receiver => {
            (tauri::include_image!("icons/receive-tray.png"), tauri::include_image!("icons/receive-window.png"))
        }
        _ => (tauri::include_image!("icons/send-tray.png"), tauri::include_image!("icons/send-window.png")),
    };
    // Windows shows it at 16 pixels in the title bar and about 24 in the taskbar.
    let window = if cfg!(windows) { tiny.clone() } else { full };
    (tiny, window)
}

/// On macOS an app is in Cmd-Tab and the Dock, or in neither. We are in both
/// while the window is open, and only in the menu bar otherwise.
fn set_in_app_switcher(app: &AppHandle, shown: bool) {
    #[cfg(target_os = "macos")]
    {
        use tauri::ActivationPolicy::{Accessory, Regular};
        if let Err(e) = app.set_activation_policy(if shown { Regular } else { Accessory }) {
            log::warn!("{e}");
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, shown);
}

pub fn show_window(app: &AppHandle) {
    open_window(app, true);
}

fn open_window(app: &AppHandle, focus: bool) {
    set_in_app_switcher(app, true);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return;
    }
    let app = app.clone();
    // Windows deadlocks if a window is created from inside some event handlers.
    std::thread::spawn(move || {
        let role = app.try_state::<Arc<Engine>>().map_or(Role::Unset, |e| e.role());
        let opening = app.state::<size::WindowSize>().opening();
        let builder = WebviewWindowBuilder::new(&app, "main", WebviewUrl::default());
        let built = builder.icon(icons(role).1).and_then(|b| {
            b.title(format!("Torrent Link Relay {}", app.package_info().version))
                .inner_size(opening.width, opening.height)
                .min_inner_size(size::MIN_WIDTH, size::MIN_HEIGHT)
                .focused(focus)
                .build()
        });
        match built {
            Ok(w) if focus => {
                let _ = w.set_focus();
            }
            Ok(_) => {}
            Err(e) => log::error!("couldn't open the window: {e}"),
        }
    });
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let menu = Menu::with_items(app, &[&item("open", "Open Torrent Link Relay")?, &item("settings", "Settings")?])?;
    if let Some(version) = updates::available(app) {
        menu.append(&item("update", &format!("Update to version {version}"))?)?;
    }
    menu.append(&item("project", "GitHub page")?)?;
    menu.append(&item("quit", "Quit")?)?;
    Ok(menu)
}

fn open_project_page(app: &AppHandle) -> anyhow::Result<()> {
    Ok(app.opener().open_url(PROJECT_PAGE, None::<&str>)?)
}

fn refresh_tray_menu(app: &AppHandle) {
    if let (Some(tray), Ok(menu)) = (app.tray_by_id("tray"), tray_menu(app)) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let mut tray = TrayIconBuilder::with_id("tray")
        .tooltip("Torrent Link Relay")
        .menu(&tray_menu(app)?)
        .show_menu_on_left_click(cfg!(target_os = "macos"))
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => show_window(app),
            "settings" => {
                *app.state::<Wanted>().0.lock().unwrap() = Some("settings");
                show_window(app);
                // A window that is already open asks for the page when told.
                let _ = app.emit("wanted", ());
            }
            "project" => {
                if let Err(e) = open_project_page(app) {
                    show_notice(app, format!("Couldn't open the browser: {e:#}"));
                }
            }
            "update" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(e) = updates::install(&app, false).await {
                        show_notice(&app, format!("Couldn't install the update: {e:#}"));
                    }
                });
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                if !cfg!(target_os = "macos") {
                    show_window(tray.app_handle());
                }
            }
        });
    tray = tray.icon(icons(app.state::<Arc<Engine>>().role()).0);
    tray.build(app)?;
    Ok(())
}

/// Tells the window and the tray about every change.
async fn forward_changes(app: AppHandle, engine: Arc<Engine>) {
    use linkrelay_core::Status;
    let mut changed = engine.subscribe();
    let mut shown_role = engine.role();
    let mut news = notify::Watcher::new(&engine.snapshot());
    let mut tell_at = None;
    loop {
        let snap = engine.snapshot();
        if tell_at.is_some_and(|at| at <= tokio::time::Instant::now()) {
            tell_at = None;
            for (title, body) in news.take(&snap) {
                notify::show(&app, &title, &body);
            }
        } else if tell_at.is_none() && news.stirred(&snap) {
            tell_at = Some(tokio::time::Instant::now() + notify::GATHER);
        }
        if snap.role != shown_role {
            shown_role = snap.role;
            let (tray_icon, window_icon) = icons(shown_role);
            if let Some(tray) = app.tray_by_id("tray") {
                let _ = tray.set_icon(Some(tray_icon));
            }
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_icon(window_icon);
            }
        }
        if let Some(tray) = app.tray_by_id("tray") {
            let waiting = snap.items.iter().filter(|i| i.status == Status::Waiting).count();
            let text = match (snap.role, waiting) {
                (Role::Sender, n) if n > 0 => format!("Torrent Link Relay: {n} waiting to send"),
                _ => "Torrent Link Relay".to_string(),
            };
            let _ = tray.set_tooltip(Some(text));
        }
        let _ = app.emit("changed", &snap);
        let time_to_tell = async {
            match tell_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            result = changed.changed() => if result.is_err() { return },
            _ = time_to_tell => continue,
        }
        tokio::time::sleep(Duration::from_millis(60)).await;
        changed.mark_unchanged();
    }
}

fn computer_name() -> String {
    let from_command = |cmd: &str, args: &[&str]| {
        let out = std::process::Command::new(cmd).args(args).output().ok()?;
        let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (out.status.success() && !name.is_empty()).then_some(name)
    };
    let name = if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()
    } else if cfg!(target_os = "macos") {
        from_command("/usr/sbin/scutil", &["--get", "ComputerName"])
    } else {
        std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    };
    name.unwrap_or_else(|| "My computer".into())
}
