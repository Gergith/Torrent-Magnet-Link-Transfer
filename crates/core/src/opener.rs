//! Handing a received link to a torrent app.
//!
//! `Opener` is the seam for other ways of doing this. A headless server would
//! add one that talks to the torrent app's web API.

use crate::link::{safe_file_stem, Link};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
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

    /// Deletes a file of the user's, if they asked for that. The desktop app
    /// moves it to the Trash instead.
    fn discard(&self, file: &Path) -> Result<()> {
        Ok(std::fs::remove_file(file)?)
    }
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

/// Leaves each link as a file in a folder that the torrent app watches. This
/// works across containers, where one can't start a program in the other.
/// qBittorrent reads both .torrent files and .magnet files, which hold a link.
pub struct WatchFolder(pub PathBuf);

impl WatchFolder {
    /// Files the torrent app hasn't taken yet.
    pub fn waiting(&self) -> usize {
        let Ok(files) = std::fs::read_dir(&self.0) else { return 0 };
        let ours = |p: &Path| p.extension().is_some_and(|e| e == "torrent" || e == "magnet");
        files.flatten().filter(|f| ours(&f.path())).count()
    }

    fn put(&self, name: &str, extension: &str, bytes: &[u8]) -> Result<()> {
        let place = || -> std::io::Result<()> {
            let stem = safe_file_stem(name);
            let target = (1..)
                .map(|n| match n {
                    1 => self.0.join(format!("{stem}.{extension}")),
                    n => self.0.join(format!("{stem} ({n}).{extension}")),
                })
                .find(|p| !p.exists())
                .expect("the numbers don't run out");
            // Renamed into place so the torrent app never sees half a file.
            let partial = self.0.join(format!(".link-relay-{}", uuid::Uuid::new_v4()));
            std::fs::write(&partial, bytes)?;
            std::fs::rename(&partial, &target).inspect_err(|_| {
                let _ = std::fs::remove_file(&partial);
            })
        };
        place().with_context(|| format!("Can't write to {}", self.0.display()))
    }
}

impl Opener for WatchFolder {
    fn open(&self, target: OpenTarget<'_>, _app: Option<&App>) -> Result<()> {
        match target {
            OpenTarget::Magnet(uri) => {
                let link = Link::magnet(uri)?;
                self.put(link.name(), "magnet", format!("{uri}\n").as_bytes())
            }
            OpenTarget::TorrentFile(path) => match Link::torrent_file(path)? {
                Link::Torrent { bytes, name } => self.put(&name, "torrent", &bytes),
                Link::Magnet { .. } => bail!("Not a torrent file"),
            },
        }
    }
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
    fn watch_folder_gets_whole_files_with_unique_names() {
        let dir = tempfile::tempdir().unwrap();
        let folder = WatchFolder(dir.path().into());
        let link = "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&dn=..%2FMy%20File";
        folder.open(OpenTarget::Magnet(link), None).unwrap();
        folder.open(OpenTarget::Magnet(link), None).unwrap();
        let source = tempfile::tempdir().unwrap();
        let torrent = source.path().join("0b9.torrent");
        std::fs::write(&torrent, b"d4:infod4:name4:nameee").unwrap();
        folder.open(OpenTarget::TorrentFile(&torrent), None).unwrap();
        let mut names: Vec<_> =
            std::fs::read_dir(dir.path()).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["_My File (2).magnet", "_My File.magnet", "name.torrent"]);
        assert_eq!(std::fs::read_to_string(dir.path().join("_My File.magnet")).unwrap(), format!("{link}\n"));
        assert_eq!(folder.waiting(), 3);
        let missing = WatchFolder(dir.path().join("gone"));
        assert!(missing.open(OpenTarget::Magnet(link), None).is_err());
    }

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
