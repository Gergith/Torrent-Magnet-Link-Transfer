//! Carrying over what an installed copy left under the app's first name, Link
//! Relay, which it had until version 0.7.0.
//!
//! Settings and default apps go by `app.linkrelay.desktop`, which hasn't
//! changed. What does go by name is starting at login and, on macOS, the app's
//! own folder. On Windows, installer.nsh removes the old copy.

use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

const OLD_NAME: &str = "Link Relay";

/// Starts at login under the new name if it did under the old one.
pub fn move_autostart(app: &AppHandle) {
    match remove_old_autostart() {
        Ok(false) => {}
        Ok(true) => {
            if let Err(e) = app.autolaunch().enable() {
                log::warn!("couldn't keep starting at login: {e}");
            }
        }
        Err(e) => log::warn!("couldn't look for the old login entry: {e}"),
    }
}

/// Returns whether there was one, and it was on.
#[cfg(windows)]
fn remove_old_autostart() -> std::io::Result<bool> {
    use winreg::{enums::*, RegKey};
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    // Where Task Manager notes what the user turned off: an odd first byte.
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let run = hkcu.open_subkey_with_flags(RUN, KEY_READ | KEY_WRITE)?;
    if run.get_raw_value(OLD_NAME).is_err() {
        return Ok(false);
    }
    run.delete_value(OLD_NAME)?;
    let Ok(approved) = hkcu.open_subkey_with_flags(APPROVED, KEY_READ | KEY_WRITE) else { return Ok(true) };
    let off = approved.get_raw_value(OLD_NAME).is_ok_and(|v| v.bytes.first().is_some_and(|b| b % 2 == 1));
    let _ = approved.delete_value(OLD_NAME);
    Ok(!off)
}

#[cfg(unix)]
fn remove_old_autostart() -> std::io::Result<bool> {
    let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) else { return Ok(false) };
    let file = if cfg!(target_os = "macos") {
        home.join("Library/LaunchAgents").join(format!("{OLD_NAME}.plist"))
    } else {
        let config = std::env::var_os("XDG_CONFIG_HOME").map(Into::into).unwrap_or_else(|| home.join(".config"));
        config.join("autostart").join(format!("{OLD_NAME}.desktop"))
    };
    match std::fs::remove_file(file) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// An update replaces what is inside the app's folder but not the folder's
/// name, which is what the Dock and Finder show. So the first start after an
/// update renames it and starts again from there.
///
/// Other starts leave it alone, because macOS may be about to hand over the
/// link that was clicked, and that would be lost.
#[cfg(target_os = "macos")]
pub fn rename_app_folder() {
    use std::os::unix::process::CommandExt;
    let after_update = || {
        let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
        let file = home.join("Library/Application Support/app.linkrelay.desktop/updates.json");
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
        saved.get("started").filter(|s| !s.is_null()).map(|_| ())
    };
    let Ok(exe) = std::env::current_exe() else { return };
    let Some((old, new)) = folders(&exe) else { return };
    if after_update().is_none() || new.exists() {
        return;
    }
    if let Err(e) = std::fs::rename(&old, &new) {
        log::warn!("couldn't rename the app: {e}");
        return;
    }
    crate::defaults::app_moved(&new);
    let Ok(inside) = exe.strip_prefix(&old) else { return };
    let error = std::process::Command::new(new.join(inside)).args(std::env::args_os().skip(1)).exec();
    // Still running from the old place, so put it back.
    log::warn!("couldn't start again: {error}");
    let _ = std::fs::rename(&new, &old);
}

/// The app's folder and what it should be called, if it has the old name.
#[cfg(any(target_os = "macos", test))]
fn folders(exe: &std::path::Path) -> Option<(std::path::PathBuf, std::path::PathBuf)> {
    let folder = exe.ancestors().nth(3)?;
    (folder.file_name()? == "Link Relay.app").then(|| (folder.into(), folder.with_file_name("Torrent Link Relay.app")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_old_folder_is_renamed() {
        let folders = |p: &str| super::folders(p.as_ref());
        let (old, new) = folders("/Applications/Link Relay.app/Contents/MacOS/torrent-link-relay").unwrap();
        assert_eq!(old.to_str(), Some("/Applications/Link Relay.app"));
        assert_eq!(new.to_str(), Some("/Applications/Torrent Link Relay.app"));
        assert!(folders("/Applications/Torrent Link Relay.app/Contents/MacOS/torrent-link-relay").is_none());
        assert!(folders("/Applications/My Relay.app/Contents/MacOS/torrent-link-relay").is_none());
        assert!(folders("/usr/bin/torrent-link-relay").is_none());
    }
}
