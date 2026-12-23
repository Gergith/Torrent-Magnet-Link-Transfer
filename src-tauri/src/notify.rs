//! Notifications about links, for when the window isn't in front.

use linkrelay_core::{Role, Snapshot, Status};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

/// Links often come in groups, such as when a laptop gets home. This gathers
/// them into one notification.
pub const GATHER: Duration = Duration::from_millis(2500);

/// The file exists while notifications are turned off.
pub struct Notifications {
    off_file: PathBuf,
    on: AtomicBool,
}

impl Notifications {
    pub fn load(off_file: PathBuf) -> Notifications {
        let on = AtomicBool::new(!off_file.exists());
        Notifications { off_file, on }
    }

    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    pub fn set(&self, on: bool) -> std::io::Result<()> {
        match on {
            true if self.off_file.exists() => std::fs::remove_file(&self.off_file)?,
            true => {}
            false => std::fs::write(&self.off_file, "")?,
        }
        self.on.store(on, Ordering::Relaxed);
        Ok(())
    }
}

pub fn show(app: &AppHandle, title: &str, body: &str) {
    let seen = app.get_webview_window("main").is_some_and(|w| w.is_focused().unwrap_or(false));
    if seen || !app.state::<Notifications>().on() {
        return;
    }
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        log::warn!("notification: {e}");
    }
}

/// What has changed since the last notification.
pub struct Watcher {
    role: Role,
    known: HashMap<String, Status>,
}

impl Watcher {
    pub fn new(snap: &Snapshot) -> Watcher {
        Watcher { role: snap.role, known: snap.items.iter().map(|i| (i.id.clone(), i.status)).collect() }
    }

    /// Whether there is, or soon will be, something to tell.
    pub fn stirred(&self, snap: &Snapshot) -> bool {
        self.role == snap.role && snap.items.iter().any(|i| self.known.get(&i.id) != Some(&i.status))
    }

    /// Titles and texts for what changed, at most one of each kind.
    pub fn take(&mut self, snap: &Snapshot) -> Vec<(String, String)> {
        let before = std::mem::replace(self, Watcher::new(snap));
        if before.role != snap.role {
            return vec![];
        }
        let changed = |status: Status| {
            let items = snap.items.iter().rev();
            items.filter(|i| i.status == status && before.known.get(&i.id) != Some(&status)).collect::<Vec<_>>()
        };
        let mut out = vec![];
        let mut tell = |status: Status, one: &str, many: &str| {
            let items = changed(status);
            let title = match items.len() {
                0 => return,
                1 => one.to_string(),
                n => format!("{n} {many}"),
            };
            let first = items[0];
            let detail = first.error.as_ref().filter(|_| status == Status::Failed);
            let mut names: Vec<_> = items.iter().take(3).map(|i| short(&i.name)).collect();
            if items.len() > 3 {
                names.push(format!("and {} more", items.len() - 3));
            }
            let body = match detail {
                Some(e) if items.len() == 1 => format!("{}\n{e}", names[0]),
                _ => names.join("\n"),
            };
            out.push((title, body));
        };
        match snap.role {
            Role::Sender => {
                tell(Status::Opened, "Link opened on the server", "links opened on the server");
                tell(Status::Failed, "A link failed", "links failed");
                if !snap.peers.iter().any(|p| p.online) {
                    tell(Status::Waiting, "Link waiting for the server", "links waiting for the server");
                }
            }
            Role::Receiver => {
                tell(Status::Opened, "Link opened", "links opened");
                tell(Status::Failed, "A link didn't open", "links didn't open");
            }
            Role::Unset => {}
        }
        out
    }
}

fn short(name: &str) -> String {
    if name.chars().count() <= 60 {
        return name.into();
    }
    name.chars().take(59).chain(['…']).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use linkrelay_core::{DefaultAppOpener, Engine};

    #[test]
    fn one_notification_for_each_kind_of_news() {
        let dir = std::env::temp_dir().join(format!("link-relay-notify-{}", std::process::id()));
        let engine = Engine::new(&dir, "x", 0, Box::new(DefaultAppOpener)).unwrap();
        for n in 0..5 {
            let link = format!("magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88{n}&dn=Link{n}");
            engine.handle_os_argument(&link).unwrap();
        }
        let mut snap = engine.snapshot();
        std::fs::remove_dir_all(&dir).unwrap();
        snap.role = Role::Sender;
        let all = std::mem::take(&mut snap.items); // newest first

        let mut watcher = Watcher::new(&snap);
        snap.items = all;
        assert!(watcher.stirred(&snap));
        let told = watcher.take(&snap);
        assert_eq!(
            told,
            [("5 links waiting for the server".to_string(), "Link0\nLink1\nLink2\nand 2 more".to_string())]
        );
        assert!(!watcher.stirred(&snap) && watcher.take(&snap).is_empty(), "told once");

        snap.items[0].status = Status::Opened;
        snap.items[1].status = Status::Failed;
        snap.items[1].error = Some("no torrent app".into());
        let told = watcher.take(&snap);
        assert_eq!(told[0], ("Link opened on the server".into(), "Link4".into()));
        assert_eq!(told[1], ("A link failed".into(), "Link3\nno torrent app".into()));

        snap.items[0].status = Status::Waiting;
        snap.role = Role::Receiver;
        assert!(watcher.take(&snap).is_empty(), "switching roles is not news");
    }
}
