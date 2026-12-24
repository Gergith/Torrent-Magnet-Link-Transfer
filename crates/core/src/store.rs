//! What is kept on disk: this computer's identity and settings, the queue, and
//! copies of queued .torrent files.

use crate::intake::{Intake, Seen};
use crate::link::{safe_file_stem, Link};
use crate::opener::App;
use crate::secure;
use anyhow::{Context, Result};
use base64::{prelude::BASE64_STANDARD as B64, Engine as _};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    #[default]
    Unset,
    Sender,
    Receiver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Magnet,
    Torrent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// On the sending computer until the other one is reachable.
    Waiting,
    Sending,
    /// On the receiving computer, not opened yet.
    Received,
    Opened,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub magnet: Option<String>,
    pub created_at: u64,
    /// When this computer learned that it was opened. Kept by `Store::update`.
    #[serde(default)]
    pub opened_at: Option<u64>,
    pub status: Status,
    pub error: Option<String>,
    /// Public key of the computer this came from or was sent to.
    pub peer: Option<String>,
    /// Where the receiver saved the .torrent file, if a folder is set.
    pub saved_to: Option<PathBuf>,
    /// The user's own file, if it came from the watched folder and is still there.
    #[serde(default)]
    pub original: Option<PathBuf>,
    /// The sender has asked for this to be opened again.
    #[serde(default)]
    pub reopen: bool,
    /// Goes up on every change so a connection can tell what is new.
    #[serde(default)]
    pub rev: u64,
}

/// A deletion the other computer hasn't confirmed yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tombstone {
    pub id: String,
    pub peer: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Peer {
    pub key: String,
    pub name: String,
    pub last_addr: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    private_key: String,
    pub public_key: String,
    pub name: String,
    #[serde(default)]
    pub role: Role,
    #[serde(default)]
    pub peers: Vec<Peer>,
    /// Pairings from the opposite role, for when this computer switches back.
    #[serde(default)]
    parked_peers: Vec<Peer>,
    #[serde(default)]
    pub open_with: Option<App>,
    #[serde(default)]
    pub save_folder: Option<PathBuf>,
    #[serde(default)]
    pub intake: Intake,
    /// How many seconds an opened link stays in the list. None keeps it.
    #[serde(default)]
    pub clear_after: Option<u64>,
}

impl Config {
    pub fn private_key(&self) -> Vec<u8> {
        B64.decode(&self.private_key).unwrap_or_default()
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Queue {
    pub items: Vec<Item>,
    #[serde(default)]
    pub tombstones: Vec<Tombstone>,
    /// The opposite role's items and deletions. Kept apart so that links we
    /// sent are never opened here, and links we received are never sent on.
    #[serde(default)]
    parked_items: Vec<Item>,
    #[serde(default)]
    parked_tombstones: Vec<Tombstone>,
}

pub struct Store {
    dir: PathBuf,
    pub config: Config,
    pub queue: Queue,
    pub seen: Seen,
}

/// Short public name for a key, used in network discovery.
pub fn device_id(public_key: &str) -> String {
    Sha256::digest(public_key.as_bytes())[..8].iter().map(|b| format!("{b:02x}")).collect()
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl Store {
    pub fn open(dir: &Path, default_name: &str) -> Result<Store> {
        fs::create_dir_all(dir.join("files")).with_context(|| format!("Can't create {}", dir.display()))?;
        let config = match load(&dir.join("config.json"))? {
            Some(c) => c,
            None => {
                let k = secure::generate_keypair()?;
                Config {
                    private_key: B64.encode(k.private),
                    public_key: B64.encode(k.public),
                    name: default_name.to_string(),
                    role: Role::Unset,
                    peers: vec![],
                    parked_peers: vec![],
                    open_with: None,
                    save_folder: None,
                    intake: Intake::default(),
                    clear_after: None,
                }
            }
        };
        let mut queue: Queue = load(&dir.join("queue.json"))?.unwrap_or_default();
        for item in &mut queue.items {
            if item.status == Status::Sending {
                item.status = Status::Waiting;
            }
        }
        let seen = load(&dir.join("seen.json")).unwrap_or_default().unwrap_or_default();
        let store = Store { dir: dir.to_path_buf(), config, queue, seen };
        store.save_config()?;
        Ok(store)
    }

    /// Each role has its own pairings and list, and finds them again when this
    /// computer switches back.
    pub fn switch_role(&mut self, role: Role) -> Result<()> {
        let old = std::mem::replace(&mut self.config.role, role);
        if old != role && old != Role::Unset && role != Role::Unset {
            // The connection that was sending these is about to end.
            for item in self.queue.items.iter_mut().filter(|i| i.status == Status::Sending) {
                item.status = Status::Waiting;
            }
            std::mem::swap(&mut self.config.peers, &mut self.config.parked_peers);
            std::mem::swap(&mut self.queue.items, &mut self.queue.parked_items);
            std::mem::swap(&mut self.queue.tombstones, &mut self.queue.parked_tombstones);
        }
        self.save_config()?;
        self.save_queue()
    }

    pub fn save_config(&self) -> Result<()> {
        save(&self.dir.join("config.json"), &self.config)
    }

    pub fn save_queue(&self) -> Result<()> {
        save(&self.dir.join("queue.json"), &self.queue)
    }

    pub fn save_seen(&self) -> Result<()> {
        save(&self.dir.join("seen.json"), &self.seen)
    }

    /// The user's file behind an entry, if it's still the same file.
    pub fn unchanged_original(&self, id: &str) -> Option<PathBuf> {
        let original = self.item(id)?.original.clone()?;
        let same = fs::read(&original).ok()? == fs::read(self.file(id)).ok()?;
        same.then_some(original)
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.queue.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.queue.items.iter_mut().find(|i| i.id == id)
    }

    /// Ids are checked to be UUIDs before they get here.
    pub fn file(&self, id: &str) -> PathBuf {
        self.dir.join("files").join(format!("{id}.torrent"))
    }

    pub fn add(&mut self, id: String, link: Link, created_at: u64, status: Status, peer: Option<String>) -> Result<()> {
        let (kind, name, magnet) = match link {
            Link::Magnet { uri, name } => (Kind::Magnet, name, Some(uri)),
            Link::Torrent { bytes, name } => {
                write_atomic(&self.file(&id), &bytes)?;
                (Kind::Torrent, name, None)
            }
        };
        self.queue.items.push(Item {
            id,
            kind,
            name,
            magnet,
            created_at,
            opened_at: None,
            status,
            error: None,
            peer,
            saved_to: None,
            original: None,
            reopen: false,
            rev: 1,
        });
        self.save_queue()
    }

    pub fn update(&mut self, id: &str, f: impl FnOnce(&mut Item)) -> Result<()> {
        if let Some(item) = self.item_mut(id) {
            let opened = item.status == Status::Opened;
            f(item);
            if item.status != Status::Opened {
                item.opened_at = None;
            } else if !opened {
                item.opened_at = Some(now_ms());
            }
            item.rev += 1;
            self.save_queue()?;
        }
        Ok(())
    }

    /// Clears the entry and our own copy. A file saved to the user's folder stays.
    pub fn remove(&mut self, id: &str) -> Option<Item> {
        let at = self.queue.items.iter().position(|i| i.id == id)?;
        let item = self.queue.items.remove(at);
        if item.kind == Kind::Torrent {
            let _ = fs::remove_file(self.file(id));
        }
        Some(item)
    }
}

/// Copies a torrent into the user's folder without replacing anything there.
pub fn save_copy(folder: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    let stem = safe_file_stem(name);
    for n in 1..1000 {
        let file = match n {
            1 => format!("{stem}.torrent"),
            n => format!("{stem} ({n}).torrent"),
        };
        let path = folder.join(file);
        match fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                f.write_all(bytes)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if fs::read(&path).is_ok_and(|old| old == bytes) {
                    return Ok(path);
                }
            }
            Err(e) => return Err(e).with_context(|| format!("Can't save to {}", folder.display())),
        }
    }
    anyhow::bail!("Too many files with the same name in {}", folder.display())
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(b) => Ok(Some(serde_json::from_slice(&b).with_context(|| format!("{} is damaged", path.display()))?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("Can't read {}", path.display())),
    }
}

fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let write = || -> std::io::Result<()> {
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    };
    write().with_context(|| format!("Can't write {}", path.display()))
}
