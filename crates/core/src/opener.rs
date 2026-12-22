//! Handing a received link to a torrent app.
//!
//! `Opener` is the seam for other ways of doing this. A headless server would
//! add one that talks to the torrent app's web API.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub enum OpenTarget<'a> {
    Magnet(&'a str),
    TorrentFile(&'a Path),
}

impl OpenTarget<'_> {
    fn as_os_str(&self) -> &std::ffi::OsStr {
        match self {
            OpenTarget::Magnet(uri) => std::ffi::OsStr::new(uri),
            OpenTarget::TorrentFile(p) => p.as_os_str(),
        }
    }
}

/// A program the user picked instead of the system default. The link follows
/// the options as one argument of its own and never passes through a shell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct App {
    pub path: String,
    #[serde(default)]
    pub options: Vec<String>,
}

pub trait Opener: Send + Sync {
    /// `app` is None for the system default.
    fn open(&self, target: OpenTarget<'_>, app: Option<&App>) -> Result<()>;
}

/// Splits typed options at spaces, keeping "quoted parts" together.
pub fn split_options(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut word: Option<String> = None;
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                word.get_or_insert_with(String::new);
            }
            c if c.is_whitespace() && !quoted => out.extend(word.take()),
            c => word.get_or_insert_with(String::new).push(c),
        }
    }
    out.extend(word);
    out
}

/// Does what clicking the link on this computer would do.
pub struct DefaultAppOpener;

impl Opener for DefaultAppOpener {
    fn open(&self, target: OpenTarget<'_>, app: Option<&App>) -> Result<()> {
        match app {
            Some(app) => open_with(target, app),
            None => open_default(target),
        }
    }
}

// Options only reach a Mac app that isn't running yet, so they aren't offered there.
#[cfg(target_os = "macos")]
fn open_with(target: OpenTarget<'_>, app: &App) -> Result<()> {
    run(Command::new("/usr/bin/open").arg("-a").arg(&app.path).arg(target.as_os_str()))
}

#[cfg(target_os = "macos")]
fn open_default(target: OpenTarget<'_>) -> Result<()> {
    run(Command::new("/usr/bin/open").arg(target.as_os_str()))
}

#[cfg(not(target_os = "macos"))]
fn open_with(target: OpenTarget<'_>, app: &App) -> Result<()> {
    run(Command::new(&app.path).args(&app.options).arg(target.as_os_str()))
        .with_context(|| format!("Couldn't open it with {}", app.path))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn open_default(target: OpenTarget<'_>) -> Result<()> {
    run(Command::new("xdg-open").arg(target.as_os_str()))
}

#[cfg(windows)]
fn open_default(target: OpenTarget<'_>) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
    let (verb, file) = (wide("open".as_ref()), wide(target.as_os_str()));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    match code {
        c if c > 32 => Ok(()),
        31 => bail!("No torrent app is set as the default on this computer"),
        c => bail!("Windows couldn't open it (error {c})"),
    }
}

/// Starts a program and reports a quick failure. A torrent app that was not
/// already running stays open, so still running after a moment means success.
fn run(cmd: &mut Command) -> Result<()> {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if std::env::var_os("APPIMAGE").is_some() {
        // Our AppImage's own libraries must not leak into other programs.
        for var in ["LD_LIBRARY_PATH", "GTK_PATH", "GIO_MODULE_DIR", "GDK_PIXBUF_MODULE_FILE", "PYTHONHOME"] {
            cmd.env_remove(var);
        }
    }
    let mut child = cmd.spawn().context("Couldn't start the program")?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            bail!("The torrent app couldn't be opened ({status})");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        assert_eq!(split_options(r#" --a=1  "--path=C:\My Files" "#), ["--a=1", r"--path=C:\My Files"]);
        assert!(split_options("  ").is_empty());
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn link_is_one_argument_and_failures_are_reported() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("app");
        std::fs::write(&script, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$0.out\"; exit \"$#\"\n").unwrap();
        std::fs::set_permissions(&script, PermissionsExt::from_mode(0o755)).unwrap();
        let app = App { path: script.display().to_string(), options: vec!["--x".into()] };
        let link = "magnet:?xt=urn:btih:a&dn=$(touch${IFS}pwned);x";
        // The script exits with its argument count, so this also covers errors.
        let e = DefaultAppOpener.open(OpenTarget::Magnet(link), Some(&app)).unwrap_err();
        assert!(format!("{e:#}").contains("exit status: 2"), "{e:#}");
        assert_eq!(std::fs::read_to_string(dir.path().join("app.out")).unwrap(), format!("--x\n{link}\n"));
    }
}
