//! Making Torrent Link Relay the app that opens magnet links and .torrent files.
//!
//! This happens only when the user asks for it on the client, never
//! at install time, so installing the receiver can't take links away from the
//! real torrent app.

pub use os::{make_default, status, unregister};

#[cfg(not(target_os = "macos"))]
pub use os::refresh;

#[cfg(target_os = "macos")]
pub use os::app_moved;

#[cfg(windows)]
mod os {
    use anyhow::Result;
    use std::path::PathBuf;
    use windows_sys::Win32::UI::Shell::{
        AssocQueryStringW, SHChangeNotify, ShellExecuteW, ASSOCF_NONE, ASSOCSTR_EXECUTABLE, SHCNE_ASSOCCHANGED,
        SHCNF_IDLIST,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use winreg::{enums::*, RegKey};

    const APP: &str = "Torrent Link Relay";
    const MAGNET_ID: &str = "LinkRelay.Magnet";
    const TORRENT_ID: &str = "LinkRelay.Torrent";
    const CAPABILITIES: &str = r"Software\LinkRelay\Capabilities";
    const MAGNET_COMMAND: &str = r"Software\Classes\magnet\shell\open\command";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn command() -> Result<String> {
        Ok(format!("\"{}\" \"%1\"", std::env::current_exe()?.display()))
    }

    fn set(path: &str, name: &str, value: &str) -> Result<()> {
        RegKey::predef(HKEY_CURRENT_USER).create_subkey(path)?.0.set_value(name, &value)?;
        Ok(())
    }

    /// The entries that are only ours. They don't make us the default.
    fn describe() -> Result<()> {
        let command = command()?;
        let icon = format!("\"{}\",0", std::env::current_exe()?.display());
        for (id, label) in [(MAGNET_ID, "Magnet link"), (TORRENT_ID, "Torrent file")] {
            let class = format!(r"Software\Classes\{id}");
            set(&class, "", label)?;
            set(&format!(r"{class}\DefaultIcon"), "", &icon)?;
            set(&format!(r"{class}\shell\open\command"), "", &command)?;
        }
        set(&format!(r"Software\Classes\{MAGNET_ID}"), "URL Protocol", "")?;

        // Lists the app in Settings > Default apps.
        set(CAPABILITIES, "ApplicationName", APP)?;
        set(CAPABILITIES, "ApplicationDescription", "Sends magnet links and torrent files to another computer")?;
        set(&format!(r"{CAPABILITIES}\UrlAssociations"), "magnet", MAGNET_ID)?;
        set(&format!(r"{CAPABILITIES}\FileAssociations"), ".torrent", TORRENT_ID)?;
        set(r"Software\RegisteredApplications", APP, CAPABILITIES)
    }

    fn register() -> Result<()> {
        describe()?;
        // Enough on its own when the user has never picked another app.
        set(r"Software\Classes\magnet", "", "URL:Magnet link")?;
        set(r"Software\Classes\magnet", "URL Protocol", "")?;
        set(MAGNET_COMMAND, "", &command()?)?;
        set(r"Software\Classes\.torrent", "", TORRENT_ID)?;
        set(r"Software\Classes\.torrent\OpenWithProgids", TORRENT_ID, "")?;
        notify();
        Ok(())
    }

    fn notify() {
        // SAFETY: this event takes no pointers.
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as _, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    }

    /// Follows the program when it has moved, as it did when it was renamed.
    pub fn refresh() {
        if let Err(e) = follow() {
            log::warn!("couldn't update the default app entries: {e:#}");
        }
    }

    fn follow() -> Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let command_of = |path: &str| hkcu.open_subkey(path).and_then(|k| k.get_value::<String, _>("")).ok();
        let (new, old) = (command()?, command_of(&format!(r"Software\Classes\{MAGNET_ID}\shell\open\command")));
        let Some(old) = old.filter(|old| *old != new) else { return Ok(()) };
        describe()?;
        // Shared, so it may belong to another app by now.
        if command_of(MAGNET_COMMAND) == Some(old) {
            set(MAGNET_COMMAND, "", &new)?;
        }
        if let Ok(apps) = hkcu.open_subkey_with_flags(r"Software\RegisteredApplications", KEY_WRITE) {
            let _ = apps.delete_value("Link Relay");
        }
        notify();
        Ok(())
    }

    pub fn make_default() -> Result<bool> {
        register()?;
        if status() == (true, true) {
            return Ok(false);
        }
        // Windows lets only the user replace an app they chose before.
        let (verb, uri) = (wide("open"), wide("ms-settings:defaultapps?registeredAppUser=Torrent%20Link%20Relay"));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                uri.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        Ok(true)
    }

    pub fn unregister() -> Result<()> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let value = |path: &str| hkcu.open_subkey(path).and_then(|k| k.get_value::<String, _>("")).unwrap_or_default();
        // Shared keys go only if they still point at us.
        if value(MAGNET_COMMAND) == command()? {
            hkcu.delete_subkey_all(r"Software\Classes\magnet")?;
        }
        if value(r"Software\Classes\.torrent") == TORRENT_ID {
            if let Ok(k) = hkcu.open_subkey_with_flags(r"Software\Classes\.torrent", KEY_WRITE) {
                let _ = k.delete_value("");
            }
        }
        if let Ok(k) = hkcu.open_subkey_with_flags(r"Software\Classes\.torrent\OpenWithProgids", KEY_WRITE) {
            let _ = k.delete_value(TORRENT_ID);
        }
        if let Ok(k) = hkcu.open_subkey_with_flags(r"Software\RegisteredApplications", KEY_WRITE) {
            let _ = k.delete_value(APP);
        }
        for path in [
            format!(r"Software\Classes\{MAGNET_ID}"),
            format!(r"Software\Classes\{TORRENT_ID}"),
            r"Software\LinkRelay".to_string(),
        ] {
            let _ = hkcu.delete_subkey_all(path);
        }
        notify();
        Ok(())
    }

    pub fn status() -> (bool, bool) {
        (opens_with_us("magnet"), opens_with_us(".torrent"))
    }

    fn opens_with_us(association: &str) -> bool {
        let assoc = wide(association);
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        // SAFETY: `len` gives the size of `buf`, and `assoc` is NUL-terminated.
        let result = unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_EXECUTABLE,
                assoc.as_ptr(),
                std::ptr::null(),
                buf.as_mut_ptr(),
                &mut len,
            )
        };
        if result != 0 {
            return false;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let exe = PathBuf::from(String::from_utf16_lossy(&buf[..end]));
        std::env::current_exe().is_ok_and(|me| me.to_string_lossy().eq_ignore_ascii_case(&exe.to_string_lossy()))
    }
}

#[cfg(target_os = "macos")]
mod os {
    use anyhow::{ensure, Result};
    use core_foundation::base::TCFType;
    use core_foundation::string::{CFString, CFStringRef};
    use core_foundation::url::{CFURLRef, CFURL};

    const BUNDLE_ID: &str = "app.linkrelay.desktop";
    const TORRENT_TYPE: &str = "org.bittorrent.torrent";
    const ALL_ROLES: u32 = u32::MAX;

    // Deprecated by Apple but still working, and the replacement (NSWorkspace)
    // is asynchronous and doesn't exist before macOS 12.
    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        static kUTTagClassFilenameExtension: CFStringRef;
        fn LSSetDefaultHandlerForURLScheme(scheme: CFStringRef, bundle_id: CFStringRef) -> i32;
        fn LSCopyDefaultHandlerForURLScheme(scheme: CFStringRef) -> CFStringRef;
        fn LSSetDefaultRoleHandlerForContentType(content: CFStringRef, role: u32, bundle_id: CFStringRef) -> i32;
        fn LSCopyDefaultRoleHandlerForContentType(content: CFStringRef, role: u32) -> CFStringRef;
        fn UTTypeCreatePreferredIdentifierForTag(
            class: CFStringRef,
            tag: CFStringRef,
            conforming_to: CFStringRef,
        ) -> CFStringRef;
        fn LSRegisterURL(url: CFURLRef, update: u8) -> i32;
    }

    /// Tells macOS where the app is now, so links keep opening it.
    pub fn app_moved(folder: &std::path::Path) {
        let Some(url) = CFURL::from_path(folder, true) else { return };
        // SAFETY: the URL is valid and outlives the call.
        let code = unsafe { LSRegisterURL(url.as_concrete_TypeRef(), 1) };
        if code != 0 {
            log::warn!("macOS didn't register the app (error {code})");
        }
    }

    /// Takes ownership of a string returned by a Copy or Create function.
    fn owned(s: CFStringRef) -> Option<String> {
        // SAFETY: per the Create Rule we hold the only reference to release.
        (!s.is_null()).then(|| unsafe { CFString::wrap_under_create_rule(s) }.to_string())
    }

    /// Torrent apps may each declare their own type for .torrent.
    fn torrent_types() -> Vec<String> {
        let ext = CFString::new("torrent");
        // SAFETY: the arguments are valid strings; a null conforming type is allowed.
        let preferred = owned(unsafe {
            UTTypeCreatePreferredIdentifierForTag(
                kUTTagClassFilenameExtension,
                ext.as_concrete_TypeRef(),
                std::ptr::null(),
            )
        });
        let mut types: Vec<String> = preferred.into_iter().collect();
        if !types.iter().any(|t| t == TORRENT_TYPE) {
            types.push(TORRENT_TYPE.into());
        }
        types
    }

    pub fn make_default() -> Result<bool> {
        let id = CFString::new(BUNDLE_ID);
        let scheme = CFString::new("magnet");
        // SAFETY: all arguments are valid strings that outlive the calls.
        let code = unsafe { LSSetDefaultHandlerForURLScheme(scheme.as_concrete_TypeRef(), id.as_concrete_TypeRef()) };
        ensure!(
            code == 0,
            "macOS refused (error {code}). Move Torrent Link Relay to the Applications folder and try again."
        );
        for t in torrent_types() {
            let t = CFString::new(&t);
            unsafe {
                LSSetDefaultRoleHandlerForContentType(t.as_concrete_TypeRef(), ALL_ROLES, id.as_concrete_TypeRef())
            };
        }
        Ok(false)
    }

    /// macOS has no "unset". The engine notices if links come back to us.
    pub fn unregister() -> Result<()> {
        Ok(())
    }

    pub fn status() -> (bool, bool) {
        let ours = |s: Option<String>| s.is_some_and(|s| s.eq_ignore_ascii_case(BUNDLE_ID));
        let scheme = CFString::new("magnet");
        let torrent = CFString::new(&torrent_types()[0]);
        // SAFETY: all arguments are valid strings that outlive the calls.
        unsafe {
            (
                ours(owned(LSCopyDefaultHandlerForURLScheme(scheme.as_concrete_TypeRef()))),
                ours(owned(LSCopyDefaultRoleHandlerForContentType(torrent.as_concrete_TypeRef(), ALL_ROLES))),
            )
        }
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod os {
    use anyhow::{ensure, Context, Result};
    use std::path::PathBuf;
    use std::process::Command;

    const DESKTOP_FILE: &str = "app.linkrelay.handler.desktop";
    const TYPES: [&str; 2] = ["x-scheme-handler/magnet", "application/x-bittorrent"];

    fn applications() -> Result<PathBuf> {
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        let data = match data {
            Some(d) => d,
            None => PathBuf::from(std::env::var_os("HOME").context("HOME is not set")?).join(".local/share"),
        };
        Ok(data.join("applications"))
    }

    /// Quotes only when needed: xdg-open's fallback for desktops it doesn't
    /// know can't read a quoted program path.
    fn exec_path(path: &str) -> String {
        let path = path.replace('%', "%%");
        if path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+%".contains(c)) {
            return path;
        }
        let mut quoted = String::from("\"");
        for c in path.chars() {
            if matches!(c, '"' | '`' | '$' | '\\') {
                quoted.push_str(r"\\");
            }
            quoted.push(c);
        }
        quoted + "\""
    }

    fn write_desktop_file() -> Result<PathBuf> {
        // An AppImage runs from a temporary mount, so point at the file itself.
        let exe = match std::env::var_os("APPIMAGE") {
            Some(p) => PathBuf::from(p),
            None => std::env::current_exe()?,
        };
        let dir = applications()?;
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join(DESKTOP_FILE),
            format!(
                "[Desktop Entry]\nType=Application\nName=Torrent Link Relay\nExec={} %u\nNoDisplay=true\nTerminal=false\nMimeType={};\n",
                exec_path(&exe.to_string_lossy()),
                TYPES.join(";")
            ),
        )?;
        let _ = Command::new("update-desktop-database").arg(&dir).status();
        Ok(dir)
    }

    /// Follows the program when it has moved, such as a newer AppImage.
    pub fn refresh() {
        if applications().is_ok_and(|d| d.join(DESKTOP_FILE).exists()) {
            if let Err(e) = write_desktop_file() {
                log::warn!("{e:#}");
            }
        }
    }

    pub fn make_default() -> Result<bool> {
        write_desktop_file()?;
        let done = Command::new("xdg-mime")
            .arg("default")
            .arg(DESKTOP_FILE)
            .args(TYPES)
            .status()
            .context("xdg-mime is missing. Install xdg-utils.")?;
        ensure!(done.success(), "xdg-mime couldn't change the default app");
        Ok(false)
    }

    pub fn unregister() -> Result<()> {
        let dir = applications()?;
        if std::fs::remove_file(dir.join(DESKTOP_FILE)).is_ok() {
            let _ = Command::new("update-desktop-database").arg(&dir).status();
        }
        Ok(())
    }

    pub fn status() -> (bool, bool) {
        let ours = |t: &str| {
            Command::new("xdg-mime")
                .args(["query", "default", t])
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == DESKTOP_FILE)
        };
        (ours(TYPES[0]), ours(TYPES[1]))
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn exec_paths() {
            assert_eq!(super::exec_path("/usr/bin/torrent-link-relay"), "/usr/bin/torrent-link-relay");
            assert_eq!(super::exec_path("/home/a b/x$"), "\"/home/a b/x\\\\$\"");
        }
    }
}
