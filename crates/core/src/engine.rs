//! Ties everything together: the queue, the connection between the two
//! computers, and opening what arrives.
//!
//! All state sits behind one lock. Every change bumps `changed`, and each task
//! (connection, opener, window) wakes up, compares the state with what it last
//! did, and does the difference. Nothing is tracked in messages alone, so a
//! dropped connection or a restart at any point only means the work is redone.

use crate::discovery::{self, Found};
use crate::intake::{self, Intake, Listing, Seen};
use crate::link::{file_from_os_argument, Link};
use crate::opener::{App, OpenTarget, Opener};
use crate::secure::{self, Connection, SecureWriter};
use crate::store::{device_id, now_ms, save_copy, Item, Kind, Peer, Role, Status, Store, Tombstone};
use crate::wire::{Msg, PROTOCOL};
use anyhow::{anyhow, bail, ensure, Context, Result};
use base64::{prelude::BASE64_STANDARD as B64, Engine as _};
use hmac::{Hmac, Mac};
use rand::Rng;
use serde::Serialize;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, watch, Semaphore};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;

pub const DEFAULT_PORT: u16 = 47126;
const RETRY_EVERY: Duration = Duration::from_secs(5);
const INTAKE_EVERY: Duration = Duration::from_secs(2);
const CLEAR_EVERY: Duration = Duration::from_secs(5);
const PING_EVERY: Duration = Duration::from_secs(10);
const PING_TIMEOUT: Duration = Duration::from_secs(20);
const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
const SEND_TIMEOUT: Duration = Duration::from_secs(120);
const SETUP_TIMEOUT: Duration = Duration::from_secs(10);
const CODE_LIFETIME: Duration = Duration::from_secs(10 * 60);
const CODE_ATTEMPTS: u32 = 5;

struct PairingCode {
    code: String,
    expires: Instant,
    attempts_left: u32,
}

struct State {
    store: Store,
    found: Vec<Found>,
    /// Open connections per paired computer.
    online: HashMap<String, usize>,
    pairing: Option<PairingCode>,
    port: Option<u16>,
    problem: Option<String>,
    intake_problem: Option<String>,
}

impl State {
    /// The user's file behind an entry that is about to be removed.
    fn file_to_discard(&self, id: &str) -> Option<PathBuf> {
        self.store.config.intake.delete_on_remove.then(|| self.store.unchanged_original(id)).flatten()
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct PeerView {
    pub key: String,
    pub name: String,
    pub online: bool,
}

/// Everything the window shows.
#[derive(Serialize, Clone, Debug)]
pub struct Snapshot {
    pub role: Role,
    pub name: String,
    pub peers: Vec<PeerView>,
    pub items: Vec<Item>,
    pub found: Vec<Found>,
    pub pairing_code: Option<String>,
    /// Where the sender can reach this computer, while a code is shown.
    pub addresses: Vec<String>,
    pub open_with: Option<App>,
    pub save_folder: Option<PathBuf>,
    pub intake: Intake,
    pub intake_problem: Option<String>,
    pub clear_after: Option<u64>,
    pub port: Option<u16>,
    pub problem: Option<String>,
}

pub struct Engine {
    state: Mutex<State>,
    changed: watch::Sender<u64>,
    opener: Box<dyn Opener>,
    tasks: Mutex<Option<JoinHandle<()>>>,
    preferred_port: u16,
}

impl Engine {
    pub fn new(dir: &Path, name: &str, port: u16, opener: Box<dyn Opener>) -> Result<Arc<Engine>> {
        let store = Store::open(dir, name)?;
        Ok(Arc::new(Engine {
            state: Mutex::new(State {
                store,
                found: vec![],
                online: HashMap::new(),
                pairing: None,
                port: None,
                problem: None,
                intake_problem: None,
            }),
            changed: watch::channel(0).0,
            opener,
            tasks: Mutex::new(None),
            preferred_port: port,
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn bump(&self) {
        self.changed.send_modify(|n| *n += 1);
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Starts, or restarts after a settings change, the work for this
    /// computer's role. Must be called inside a Tokio runtime.
    pub fn start(self: &Arc<Self>) {
        let mut tasks = self.tasks.lock().unwrap();
        if let Some(old) = tasks.take() {
            old.abort();
        }
        let role = {
            let mut st = self.state();
            st.found.clear();
            st.port = None;
            st.pairing = None;
            st.problem = None;
            st.store.config.role
        };
        let me = self.clone();
        *tasks = match role {
            Role::Unset => None,
            // Each role's tasks live in a JoinSet, so aborting the parent ends them all.
            Role::Sender => Some(tokio::spawn(async move {
                let mut set = JoinSet::new();
                set.spawn(me.clone().browse_loop());
                set.spawn(me.clone().intake_loop());
                set.spawn(me.clone().clear_loop());
                set.spawn(me.sender_loop());
                while set.join_next().await.is_some() {}
            })),
            Role::Receiver => Some(tokio::spawn(async move {
                let mut set = JoinSet::new();
                set.spawn(me.clone().opener_loop());
                set.spawn(me.clone().clear_loop());
                set.spawn(me.receiver_loop());
                while set.join_next().await.is_some() {}
            })),
        };
        drop(tasks);
        self.bump();
    }

    // ----- what the window can do -----

    pub fn snapshot(&self) -> Snapshot {
        let st = self.state();
        let c = &st.store.config;
        let pairing_code = st.pairing.as_ref().filter(|p| p.expires > Instant::now()).map(|p| p.code.clone());
        let addresses = match (&pairing_code, st.port) {
            // The sender assumes the usual port when none is typed.
            (Some(_), Some(DEFAULT_PORT)) => discovery::local_addresses().iter().map(|ip| ip.to_string()).collect(),
            (Some(_), Some(port)) => discovery::local_addresses().iter().map(|ip| format!("{ip}:{port}")).collect(),
            _ => vec![],
        };
        let mut items = st.store.queue.items.clone();
        items.reverse();
        Snapshot {
            role: c.role,
            name: c.name.clone(),
            peers: c
                .peers
                .iter()
                .map(|p| PeerView { key: p.key.clone(), name: p.name.clone(), online: st.online.contains_key(&p.key) })
                .collect(),
            items,
            found: st.found.clone(),
            pairing_code,
            addresses,
            open_with: c.open_with.clone(),
            save_folder: c.save_folder.clone(),
            intake: c.intake.clone(),
            intake_problem: st.intake_problem.clone(),
            clear_after: c.clear_after,
            port: st.port,
            problem: st.problem.clone(),
        }
    }

    pub fn role(&self) -> Role {
        self.state().store.config.role
    }

    pub fn set_role(self: &Arc<Self>, role: Role) -> Result<()> {
        {
            let mut st = self.state();
            if st.store.config.role == role {
                return Ok(());
            }
            st.store.switch_role(role)?;
            // Files that arrived while this was a server aren't meant for sending.
            if role == Role::Sender {
                if let Some(folder) = st.store.config.intake.watched().map(PathBuf::from) {
                    st.store.seen = Seen::start(&folder).unwrap_or_default();
                    st.store.save_seen()?;
                }
            }
        }
        self.start();
        Ok(())
    }

    pub fn set_name(self: &Arc<Self>, name: &str) -> Result<()> {
        let name: String = name.trim().chars().take(60).collect();
        ensure!(!name.is_empty(), "Enter a name");
        {
            let mut st = self.state();
            if st.store.config.name == name {
                return Ok(());
            }
            st.store.config.name = name;
            st.store.save_config()?;
        }
        self.start();
        Ok(())
    }

    pub fn set_open_with(&self, app: Option<App>) -> Result<()> {
        let mut st = self.state();
        st.store.config.open_with = app;
        st.store.save_config()?;
        drop(st);
        self.bump();
        Ok(())
    }

    pub fn set_save_folder(&self, folder: Option<PathBuf>) -> Result<()> {
        if let Some(f) = &folder {
            ensure!(f.is_dir(), "{} is not a folder", f.display());
        }
        let mut st = self.state();
        st.store.config.save_folder = folder;
        st.store.save_config()?;
        drop(st);
        self.bump();
        Ok(())
    }

    /// Handles a link or file the operating system passed to us.
    pub fn handle_os_argument(&self, arg: &str) -> Result<()> {
        let link = Link::from_os_argument(arg)?;
        if self.role() == Role::Receiver {
            return self.clicked_on_receiver(link);
        }
        let file = file_from_os_argument(arg).ok().filter(|f| self.state().store.config.intake.covers(f));
        if let Some(file) = &file {
            let mut st = self.state();
            st.store.seen.add_file(file);
            st.store.save_seen()?;
        }
        self.add(link, file)
    }

    /// `original` is the user's file, if it's in the watched folder.
    fn add(&self, link: Link, original: Option<PathBuf>) -> Result<()> {
        let mut st = self.state();
        // A double click shouldn't send the same thing twice.
        let same = |i: &Item| match &link {
            Link::Magnet { uri, .. } => i.magnet.as_deref() == Some(uri),
            Link::Torrent { bytes, name } => {
                i.kind == Kind::Torrent
                    && i.name == *name
                    && std::fs::read(st.store.file(&i.id)).is_ok_and(|b| b == *bytes)
            }
        };
        // A browser may open a download that we also find in the folder.
        let window = if original.is_some() { 30_000 } else { 3000 };
        let recent = now_ms().saturating_sub(window);
        let queued = |i: &Item| i.status == Status::Waiting || i.created_at > recent;
        let known = st.store.queue.items.iter().find(|i| queued(i) && same(i)).map(|i| i.id.clone());
        let id = match known {
            Some(id) => id,
            None => {
                let id = uuid::Uuid::new_v4().to_string();
                st.store.add(id.clone(), link, now_ms(), Status::Waiting, None)?;
                id
            }
        };
        let mut discard = None;
        if original.is_some() {
            if st.store.config.intake.delete_on_add {
                discard = original;
            } else if let Some(item) = st.store.item_mut(&id) {
                item.original = original;
                st.store.save_queue()?;
            }
        }
        drop(st);
        self.discard(discard);
        self.bump();
        Ok(())
    }

    /// Deletes files of the user's, which they turned on in the settings.
    fn discard(&self, files: impl IntoIterator<Item = PathBuf>) {
        for file in files {
            if let Err(e) = self.opener.discard(&file) {
                log::warn!("{}: {e:#}", file.display());
                self.state().intake_problem = Some(format!("Couldn't delete {}: {e:#}", file.display()));
            }
        }
    }

    /// Client: which folder to take new .torrent files from, if any.
    pub fn set_intake(&self, intake: Intake) -> Result<()> {
        let old = self.state().store.config.intake.clone();
        // Looking may take a while, or ask the user for permission on macOS.
        let start = match intake.watched() {
            Some(folder) if old.watched() != Some(folder) => Some(Seen::start(folder)?),
            _ => None,
        };
        let mut st = self.state();
        if let Some(seen) = start {
            st.store.seen = seen;
            st.store.save_seen()?;
        }
        st.store.config.intake = intake;
        st.intake_problem = None;
        st.store.save_config()?;
        drop(st);
        self.bump();
        Ok(())
    }

    async fn intake_loop(self: Arc<Self>) {
        let mut before = Listing::new();
        loop {
            let me = self.clone();
            let last = std::mem::take(&mut before);
            before = tokio::task::spawn_blocking(move || me.look_for_files(&last)).await.unwrap_or_default();
            tokio::time::sleep(INTAKE_EVERY).await;
        }
    }

    fn look_for_files(&self, before: &Listing) -> Listing {
        let Some(folder) = self.state().store.config.intake.watched().map(PathBuf::from) else {
            return Listing::new();
        };
        let listed = intake::list(&folder);
        let mut st = self.state();
        // The settings may have changed while we were looking.
        if st.store.config.intake.watched() != Some(&folder) {
            return Listing::new();
        }
        let now = match listed {
            Ok(now) => now,
            Err(e) => {
                let problem = Some(format!("{e:#}"));
                if st.intake_problem != problem {
                    st.intake_problem = problem;
                    drop(st);
                    self.bump();
                }
                return Listing::new();
            }
        };
        if st.intake_problem.as_ref().is_some_and(|p| p.starts_with(intake::CANT_LOOK)) {
            st.intake_problem = None;
            self.bump();
        }
        if !st.store.seen.is_for(&folder) {
            // The record is missing, so there's no telling what is new.
            st.store.seen = Seen::from_listing(&folder, now.clone());
        }
        let (ready, mut save) = st.store.seen.new_files(before, &now);
        drop(st);
        for (name, stamp) in ready {
            let file = folder.join(&name);
            // Still locked by a browser or a virus scanner: next time.
            let Ok(bytes) = std::fs::read(&file) else { continue };
            self.state().store.seen.add(&name, stamp);
            save = true;
            let added = Link::torrent(bytes).and_then(|link| self.add(link, Some(file)));
            if let Err(e) = added {
                // Looked at again if it changes.
                log::info!("skipped {name}: {e:#}");
            }
        }
        if save {
            if let Err(e) = self.state().store.save_seen() {
                log::warn!("{e:#}");
            }
        }
        now
    }

    /// On the receiver, a link reaches us only if we are the default app there.
    /// Passing it to the default app again would loop forever.
    fn clicked_on_receiver(&self, link: Link) -> Result<()> {
        const LOOP: &str = "Torrent Link Relay is the default app on this computer. Choose your torrent app in Settings, or make it the default.";
        let mut st = self.state();
        if let Some(app) = st.store.config.open_with.clone() {
            // Still useful: the user clicked something on the receiver itself.
            let file = match &link {
                Link::Magnet { .. } => None,
                Link::Torrent { bytes, name } => {
                    let dir = std::env::temp_dir();
                    Some(save_copy(&dir, name, bytes)?)
                }
            };
            drop(st);
            return match (&link, &file) {
                (Link::Magnet { uri, .. }, _) => self.opener.open(OpenTarget::Magnet(uri), Some(&app)),
                (_, Some(path)) => self.opener.open(OpenTarget::TorrentFile(path), Some(&app)),
                _ => Ok(()),
            };
        }
        let bounced = st.store.queue.items.iter().rev().find(|i| {
            matches!(i.status, Status::Received | Status::Opened)
                && match &link {
                    Link::Magnet { uri, .. } => i.magnet.as_deref() == Some(uri),
                    Link::Torrent { name, .. } => i.kind == Kind::Torrent && i.name == *name,
                }
        });
        if let Some(id) = bounced.map(|i| i.id.clone()) {
            st.store.update(&id, |i| {
                i.status = Status::Failed;
                i.error = Some(LOOP.into());
            })?;
        }
        drop(st);
        self.bump();
        bail!(LOOP)
    }

    pub fn delete(&self, ids: &[String]) -> Result<()> {
        let mut st = self.state();
        let mut discard = vec![];
        for id in ids {
            discard.extend(st.file_to_discard(id));
            let Some(item) = st.store.remove(id) else { continue };
            // Only a computer that may have the item needs to hear about it.
            if let Some(peer) = item.peer.filter(|p| st.store.config.peers.iter().any(|x| x.key == *p)) {
                st.store.queue.tombstones.push(Tombstone { id: item.id, peer });
            }
        }
        st.store.save_queue()?;
        drop(st);
        self.discard(discard);
        self.bump();
        Ok(())
    }

    /// Clears opened links from both lists by itself after this many seconds.
    pub fn set_clear_after(&self, seconds: Option<u64>) -> Result<()> {
        let mut st = self.state();
        st.store.config.clear_after = seconds;
        st.store.save_config()?;
        drop(st);
        self.bump();
        Ok(())
    }

    async fn clear_loop(self: Arc<Self>) {
        loop {
            tokio::time::sleep(CLEAR_EVERY).await;
            let old = self.opened_long_enough(now_ms());
            if !old.is_empty() {
                if let Err(e) = self.delete(&old) {
                    log::warn!("couldn't clear opened links: {e:#}");
                }
            }
        }
    }

    fn opened_long_enough(&self, now: u64) -> Vec<String> {
        let st = self.state();
        let Some(seconds) = st.store.config.clear_after else { return vec![] };
        let before = now.saturating_sub(seconds.saturating_mul(1000));
        let items = st.store.queue.items.iter();
        // Links opened by a version that didn't note the time count from when they were added.
        items
            .filter(|i| i.status == Status::Opened && !i.reopen && i.opened_at.unwrap_or(i.created_at) <= before)
            .map(|i| i.id.clone())
            .collect()
    }

    /// Opens an item again on the receiver, from either end.
    pub fn retry(&self, id: &str) -> Result<()> {
        let mut st = self.state();
        let sender = st.store.config.role != Role::Receiver;
        st.store.update(id, |i| {
            i.error = None;
            match (sender, &i.peer) {
                (true, Some(_)) => i.reopen = true,
                (true, None) => i.status = Status::Waiting,
                (false, _) => i.status = Status::Received,
            }
        })?;
        drop(st);
        self.bump();
        Ok(())
    }

    /// Client: opens a sent or waiting item on this computer too. It changes
    /// nothing on the server or in the list.
    pub fn open_here(&self, id: &str) -> Result<()> {
        let (item, app, file) = {
            let st = self.state();
            let item = st.store.item(id).context("It's no longer in the list")?.clone();
            (item, st.store.config.open_with.clone(), st.store.file(id))
        };
        let target = match &item.magnet {
            Some(uri) => OpenTarget::Magnet(uri),
            None => {
                ensure!(file.is_file(), "The torrent file is missing");
                OpenTarget::TorrentFile(&file)
            }
        };
        self.opener.open(target, app.as_ref())
    }

    pub fn unpair(self: &Arc<Self>, key: &str) -> Result<()> {
        {
            let mut st = self.state();
            st.store.config.peers.retain(|p| p.key != key);
            st.store.queue.tombstones.retain(|t| t.peer != key);
            st.store.save_config()?;
            st.store.save_queue()?;
        }
        self.start();
        Ok(())
    }

    // ----- pairing -----

    /// Receiver: show a code to type on the sending computer.
    pub fn open_pairing(&self) -> Result<String> {
        let code = format!("{:06}", rand::thread_rng().gen_range(0..1_000_000));
        let mut st = self.state();
        ensure!(st.store.config.role == Role::Receiver, "This computer isn't the server");
        st.pairing = Some(PairingCode {
            code: code.clone(),
            expires: Instant::now() + CODE_LIFETIME,
            attempts_left: CODE_ATTEMPTS,
        });
        drop(st);
        self.bump();
        Ok(code)
    }

    pub fn close_pairing(&self) {
        self.state().pairing = None;
        self.bump();
    }

    /// Sender: pair with the receiver at one of `addrs` using its code.
    pub async fn pair(self: &Arc<Self>, addrs: &[String], code: &str) -> Result<()> {
        ensure!(self.role() == Role::Sender, "This computer isn't the client");
        let code: String = code.chars().filter(char::is_ascii_digit).collect();
        ensure!(code.len() == 6, "The code has 6 digits");
        let (private, name) = self.identity();

        let mut last_error = anyhow!("No address to connect to");
        for addr in addrs {
            let addr = with_port(addr);
            let stream = match timeout(Duration::from_secs(4), TcpStream::connect(&addr)).await {
                Ok(Ok(s)) => s,
                _ => {
                    last_error = anyhow!(
                        "Couldn't reach {addr}. Check that Torrent Link Relay is open there and allowed through its firewall."
                    );
                    continue;
                }
            };
            let peer = timeout(Duration::from_secs(15), pair_as_sender(stream, &private, &name, &code))
                .await
                .map_err(|_| anyhow!("The server stopped answering"))??;
            {
                let mut st = self.state();
                // A sender has one receiver. Things it hasn't confirmed go to the new one.
                let old: Vec<_> = st.store.config.peers.drain(..).map(|p| p.key).collect();
                if !old.contains(&peer.key) {
                    st.store.queue.tombstones.clear();
                }
                st.store.config.peers.push(Peer { last_addr: Some(addr), ..peer });
                st.store.save_config()?;
                st.store.save_queue()?;
            }
            self.start();
            return Ok(());
        }
        Err(last_error)
    }

    async fn pair_as_receiver(&self, conn: &mut Connection, peer_name: String) -> Result<()> {
        let Msg::PairStart { spake } = recv(conn).await? else { bail!("Unexpected message") };
        let code = {
            let mut st = self.state();
            match &mut st.pairing {
                Some(p) if p.expires > Instant::now() && p.attempts_left > 0 => {
                    // Counted before answering, so hanging up early doesn't give free guesses.
                    p.attempts_left -= 1;
                    Some(p.code.clone())
                }
                _ => None,
            }
        };
        let Some(code) = code else {
            let reason = "Show a new pairing code on the server, then try again.".to_string();
            conn.writer.send(&Msg::Reject { reason }).await?;
            bail!("No pairing code is active");
        };
        let (spake_b, reply) = Spake2::<Ed25519Group>::start_b(&Password::new(&code), &id_a(), &id_b());
        let key = spake_b.finish(&B64.decode(spake)?).map_err(|e| anyhow!("Pairing failed: {e:?}"))?;
        let confirm = B64.encode(proof(&key, "receiver", conn).finalize().into_bytes());
        conn.writer.send(&Msg::PairReply { spake: B64.encode(reply), confirm }).await?;

        let Msg::PairConfirm { confirm } = recv(conn).await? else { bail!("Unexpected message") };
        proof(&key, "sender", conn).verify_slice(&B64.decode(confirm)?).map_err(|_| anyhow!("Wrong code"))?;

        let key = B64.encode(&conn.remote_key);
        let name = {
            let mut st = self.state();
            st.pairing = None;
            st.store.config.peers.retain(|p| p.key != key);
            st.store.config.peers.push(Peer { key, name: peer_name, last_addr: None });
            st.store.save_config()?;
            st.store.config.name.clone()
        };
        self.bump();
        conn.writer.send(&Msg::PairDone { name }).await
    }

    fn identity(&self) -> (Vec<u8>, String) {
        let st = self.state();
        (st.store.config.private_key(), st.store.config.name.clone())
    }

    fn set_problem(&self, problem: Option<String>) {
        let mut st = self.state();
        if st.problem != problem {
            st.problem = problem;
            drop(st);
            self.bump();
        }
    }

    // ----- sender -----

    async fn browse_loop(self: Arc<Self>) {
        loop {
            let me = self.clone();
            let browse = discovery::browse(move |list| {
                let mut st = me.state();
                if st.found != list {
                    st.found = list;
                    drop(st);
                    me.bump();
                }
            });
            // Searches slow down over time, so start afresh now and then while
            // the other computer is missing. A laptop may just have come home.
            let refresh = async {
                loop {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    if self.state().online.is_empty() {
                        break;
                    }
                }
            };
            tokio::select! {
                r = browse => {
                    if let Err(e) = r {
                        log::warn!("network search failed: {e:#}");
                    }
                    tokio::time::sleep(RETRY_EVERY).await;
                }
                _ = refresh => {}
            }
        }
    }

    async fn sender_loop(self: Arc<Self>) {
        let mut changed = self.subscribe();
        loop {
            changed.mark_unchanged();
            let target = {
                let st = self.state();
                st.store.config.peers.first().map(|p| {
                    let id = device_id(&p.key);
                    let mut addrs: Vec<String> =
                        st.found.iter().filter(|f| f.id == id).flat_map(|f| f.addrs.clone()).collect();
                    addrs.extend(p.last_addr.clone().filter(|a| !addrs.contains(a)));
                    (p.key.clone(), addrs)
                })
            };
            if let Some((key, addrs)) = target {
                for addr in addrs {
                    match self.connect_and_sync(&key, &addr).await {
                        Ok(()) => {}
                        Err(e) => log::debug!("{addr}: {e:#}"),
                    }
                }
            }
            tokio::select! {
                _ = changed.changed() => tokio::time::sleep(Duration::from_millis(300)).await,
                _ = tokio::time::sleep(RETRY_EVERY) => {}
            }
        }
    }

    async fn connect_and_sync(self: &Arc<Self>, key: &str, addr: &str) -> Result<()> {
        let (private, name) = self.identity();
        let expected = B64.decode(key)?;
        let stream = timeout(Duration::from_secs(3), TcpStream::connect(addr)).await??;
        let conn = timeout(SETUP_TIMEOUT, async {
            let mut conn = secure::connect(stream, &private, Some(&expected)).await?;
            conn.writer.send(&Msg::Hello { protocol: PROTOCOL, name, pairing: false }).await?;
            match conn.reader.recv().await? {
                Msg::Welcome { name } => {
                    let mut st = self.state();
                    if let Some(p) = st.store.config.peers.iter_mut().find(|p| p.key == key) {
                        if p.name != name || p.last_addr.as_deref() != Some(addr) {
                            p.name = name;
                            p.last_addr = Some(addr.to_string());
                            st.store.save_config()?;
                        }
                    }
                }
                Msg::Reject { reason } => {
                    self.set_problem(Some(reason.clone()));
                    bail!(reason)
                }
                _ => bail!("Unexpected message"),
            }
            anyhow::Ok(conn)
        })
        .await??;
        self.set_problem(None);
        self.session(conn, key.to_string(), Role::Sender).await
    }

    // ----- receiver -----

    async fn receiver_loop(self: Arc<Self>) {
        // After a restart, the listener from before may take a moment to let go of
        // the port. Clients that were given an address count on this one.
        let mut patience = 20;
        let listener = loop {
            let bound = match TcpListener::bind(("0.0.0.0", self.preferred_port)).await {
                Err(_) if patience > 0 => {
                    patience -= 1;
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
                Err(_) => TcpListener::bind(("0.0.0.0", 0)).await,
                bound => bound,
            };
            match bound {
                Ok(l) => break l,
                Err(e) => {
                    self.set_problem(Some(format!("Can't listen on the network: {e}")));
                    tokio::time::sleep(RETRY_EVERY).await;
                }
            }
        };
        let port = listener.local_addr().map_or(0, |a| a.port());
        let (id, name) = {
            let mut st = self.state();
            st.port = Some(port);
            (device_id(&st.store.config.public_key), st.store.config.name.clone())
        };
        self.bump();
        let _announcement = discovery::announce(&id, &name, port)
            .map_err(|e| self.set_problem(Some(format!("Other computers can't find this one automatically: {e:#}"))));

        let slots = Arc::new(Semaphore::new(32));
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                accepted = listener.accept() => match accepted {
                    Ok((stream, addr)) => {
                        let Ok(slot) = slots.clone().try_acquire_owned() else { continue };
                        let me = self.clone();
                        connections.spawn(async move {
                            let _slot = slot;
                            if let Err(e) = me.serve(stream).await {
                                log::debug!("{addr}: {e:#}");
                            }
                        });
                    }
                    Err(e) => {
                        log::warn!("accept failed: {e}");
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                },
                Some(_) = connections.join_next() => {}
            }
        }
    }

    async fn serve(self: Arc<Self>, stream: TcpStream) -> Result<()> {
        let (private, my_name) = self.identity();
        let mut conn = timeout(SETUP_TIMEOUT, secure::accept(stream, &private)).await??;
        let Msg::Hello { protocol, name, pairing } = recv(&mut conn).await? else { bail!("Unexpected message") };
        let name: String = name.chars().filter(|c| !c.is_control()).take(60).collect();
        if protocol != PROTOCOL {
            let reason =
                "The client and the server run different versions of Torrent Link Relay. Update both.".to_string();
            conn.writer.send(&Msg::Reject { reason }).await?;
            bail!("protocol version {protocol}");
        }
        if pairing {
            return self.pair_as_receiver(&mut conn, name).await;
        }
        let key = B64.encode(&conn.remote_key);
        let known = {
            let mut st = self.state();
            match st.store.config.peers.iter_mut().find(|p| p.key == key) {
                Some(p) => {
                    if p.name != name {
                        p.name = name;
                        st.store.save_config()?;
                    }
                    true
                }
                None => false,
            }
        };
        if !known {
            let reason = "The server no longer knows this client. Pair them again.".to_string();
            conn.writer.send(&Msg::Reject { reason }).await?;
            bail!("not paired");
        }
        conn.writer.send(&Msg::Welcome { name: my_name }).await?;
        self.session(conn, key, Role::Receiver).await
    }

    /// Opens what has arrived, one at a time and oldest first.
    async fn opener_loop(self: Arc<Self>) {
        let mut changed = self.subscribe();
        loop {
            changed.mark_unchanged();
            let next = {
                let st = self.state();
                st.store.queue.items.iter().find(|i| i.status == Status::Received).cloned()
            };
            let Some(item) = next else {
                let _ = changed.changed().await;
                continue;
            };
            let me = self.clone();
            let id = item.id.clone();
            let rev = item.rev;
            let result =
                tokio::task::spawn_blocking(move || me.open_item(&item)).await.unwrap_or_else(|e| Err(anyhow!("{e}")));
            self.record_opened(&id, rev, result);
            // Give a torrent app that is just starting a moment between links.
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    fn record_opened(&self, id: &str, rev: u64, result: Result<Option<PathBuf>>) {
        let mut st = self.state();
        // The item may have been deleted, or bounced back to us, meanwhile.
        if st.store.item(id).is_some_and(|i| i.status == Status::Received && i.rev == rev) {
            let saved = st.store.update(id, |i| match result {
                Ok(saved_to) => {
                    i.status = Status::Opened;
                    i.error = None;
                    i.saved_to = saved_to;
                }
                Err(e) => {
                    i.status = Status::Failed;
                    i.error = Some(format!("{e:#}"));
                }
            });
            if let Err(e) = saved {
                log::error!("{e:#}");
            }
        }
        drop(st);
        self.bump();
    }

    fn open_item(&self, item: &Item) -> Result<Option<PathBuf>> {
        let (app, folder, file) = {
            let st = self.state();
            let c = &st.store.config;
            (c.open_with.clone(), c.save_folder.clone(), st.store.file(&item.id))
        };
        match (&item.kind, &item.magnet) {
            (Kind::Magnet, Some(uri)) => {
                self.opener.open(OpenTarget::Magnet(uri), app.as_ref())?;
                Ok(None)
            }
            (Kind::Magnet, None) => bail!("The magnet link is missing"),
            (Kind::Torrent, _) => {
                let saved = match folder {
                    Some(folder) => {
                        let bytes = std::fs::read(&file).context("The torrent file is missing")?;
                        Some(save_copy(&folder, &item.name, &bytes)?)
                    }
                    None => None,
                };
                self.opener.open(OpenTarget::TorrentFile(saved.as_deref().unwrap_or(&file)), app.as_ref())?;
                Ok(saved)
            }
        }
    }

    // ----- a live connection, on either end -----

    async fn session(self: &Arc<Self>, conn: Connection, peer: String, role: Role) -> Result<()> {
        let Connection { mut reader, mut writer, .. } = conn;
        reader.allow_large_messages();
        let last_heard = reader.last_heard();
        let (tx, mut inbox) = mpsc::unbounded_channel();
        let mut reading = JoinSet::new();
        reading.spawn(async move {
            loop {
                let msg = reader.recv().await;
                let stop = msg.is_err();
                if tx.send(msg).is_err() || stop {
                    break;
                }
            }
        });

        let _online = Online::new(self, &peer);
        let mut changed = self.subscribe();
        let mut done = Progress::default();
        let mut ping = tokio::time::interval(PING_EVERY);
        let mut ping_sent: Option<Instant> = None;
        loop {
            changed.mark_unchanged();
            if !self.state().store.config.peers.iter().any(|p| p.key == peer) {
                bail!("no longer paired");
            }
            while let Some(msg) = self.next_message(&peer, role, &mut done)? {
                send(&mut writer, &msg).await?;
            }
            tokio::select! {
                biased;
                msg = inbox.recv() => {
                    let msg = msg.context("Disconnected")??;
                    if let Some(reply) = self.handle(&peer, role, msg, &mut done)? {
                        send(&mut writer, &reply).await?;
                    }
                }
                _ = changed.changed() => {}
                _ = ping.tick() => {
                    let heard = *last_heard.lock().unwrap();
                    if role == Role::Receiver {
                        ensure!(heard.elapsed() < IDLE_TIMEOUT, "Connection lost");
                        continue;
                    }
                    match ping_sent {
                        Some(at) if heard < at => ensure!(at.elapsed() < PING_TIMEOUT, "Connection lost"),
                        _ => {
                            ping_sent = Some(Instant::now());
                            send(&mut writer, &Msg::Ping).await?;
                        }
                    }
                }
            }
        }
    }

    /// The next thing the other computer needs to hear, if any.
    fn next_message(&self, peer: &str, role: Role, done: &mut Progress) -> Result<Option<Msg>> {
        let mut st = self.state();
        ensure!(st.store.config.role == role, "This computer switched roles");
        let deletion = st.store.queue.tombstones.iter().find(|t| t.peer == peer && !done.deletes.contains(&t.id));
        if let Some(t) = deletion {
            done.deletes.insert(t.id.clone());
            return Ok(Some(Msg::Delete { id: t.id.clone() }));
        }
        if role == Role::Receiver {
            let news = st
                .store
                .queue
                .items
                .iter()
                .find(|i| i.peer.as_deref() == Some(peer) && done.reported.get(&i.id) != Some(&i.rev));
            return Ok(news.map(|i| {
                done.reported.insert(i.id.clone(), i.rev);
                Msg::Status { id: i.id.clone(), status: i.status, error: i.error.clone() }
            }));
        }
        let again = st
            .store
            .queue
            .items
            .iter()
            .find(|i| i.reopen && i.peer.as_deref() == Some(peer) && !done.reopens.contains(&i.id));
        if let Some(i) = again {
            done.reopens.insert(i.id.clone());
            return Ok(Some(Msg::Reopen { id: i.id.clone() }));
        }
        let Some(item) = st.store.queue.items.iter().find(|i| i.status == Status::Waiting).cloned() else {
            return Ok(None);
        };
        let payload = match item.kind {
            Kind::Magnet => item.magnet.clone().context("missing link"),
            Kind::Torrent => std::fs::read(st.store.file(&item.id)).map(|b| B64.encode(b)).map_err(Into::into),
        };
        let msg = match payload {
            Ok(data) => {
                st.store.update(&item.id, |i| {
                    i.status = Status::Sending;
                    i.peer = Some(peer.to_string());
                })?;
                Msg::Item { id: item.id, kind: item.kind, name: item.name, data, created_at: item.created_at }
            }
            Err(e) => {
                st.store.update(&item.id, |i| {
                    i.status = Status::Failed;
                    i.error = Some(format!("Couldn't read the queued file: {e}"));
                })?;
                Msg::Ping
            }
        };
        drop(st);
        self.bump();
        Ok(Some(msg))
    }

    fn handle(&self, peer: &str, role: Role, msg: Msg, done: &mut Progress) -> Result<Option<Msg>> {
        let mut st = self.state();
        ensure!(st.store.config.role == role, "This computer switched roles");
        let owned = |st: &State, id: &str| st.store.item(id).is_some_and(|i| i.peer.as_deref() == Some(peer));
        let mut discard = None;
        let failed = |id: String, error: String| Msg::Status { id, status: Status::Failed, error: Some(error) };
        let reply = match (role, msg) {
            (_, Msg::Ping) => return Ok(Some(Msg::Pong)),
            (_, Msg::Pong) => return Ok(None),
            (_, Msg::Delete { id }) => {
                if owned(&st, &id) {
                    discard = st.file_to_discard(&id);
                    st.store.remove(&id);
                    st.store.save_queue()?;
                }
                Some(Msg::DeleteAck { id })
            }
            (_, Msg::DeleteAck { id }) => {
                st.store.queue.tombstones.retain(|t| !(t.id == id && t.peer == peer));
                st.store.save_queue()?;
                done.deletes.remove(&id);
                None
            }
            (Role::Receiver, Msg::Item { id, kind, name: _, data, created_at }) => {
                ensure!(uuid::Uuid::parse_str(&id).is_ok_and(|u| u.to_string() == id), "Bad item id");
                if st.store.queue.tombstones.iter().any(|t| t.id == id) {
                    done.deletes.remove(&id); // deleted here already: say so again
                    None
                } else if st.store.item(&id).is_some() {
                    done.reported.remove(&id); // our earlier answer got lost
                    None
                } else {
                    let link = match kind {
                        Kind::Magnet => Link::magnet(&data),
                        Kind::Torrent => B64.decode(data).map_err(Into::into).and_then(Link::torrent),
                    };
                    let stored = link.and_then(|link| {
                        st.store.add(id.clone(), link, created_at, Status::Received, Some(peer.to_string()))
                    });
                    stored.err().map(|e| failed(id, format!("{e:#}")))
                }
            }
            (Role::Receiver, Msg::Reopen { id }) => {
                if owned(&st, &id) {
                    st.store.update(&id, |i| {
                        i.status = Status::Received;
                        i.error = None;
                    })?;
                    None
                } else {
                    Some(failed(id, "It's no longer on the server.".into()))
                }
            }
            (Role::Sender, Msg::Status { id, status, error }) => {
                ensure!(!matches!(status, Status::Waiting | Status::Sending), "Unexpected status");
                if owned(&st, &id) {
                    let asked = done.reopens.remove(&id);
                    st.store.update(&id, |i| {
                        i.status = status;
                        i.error = error;
                        i.reopen &= !asked;
                    })?;
                }
                None
            }
            _ => bail!("Unexpected message"),
        };
        drop(st);
        self.discard(discard);
        self.bump();
        Ok(reply)
    }
}

/// What has already been said on one connection.
#[derive(Default)]
struct Progress {
    deletes: HashSet<String>,
    reopens: HashSet<String>,
    reported: HashMap<String, u64>,
}

/// Marks a computer as connected for as long as it exists.
struct Online {
    engine: Arc<Engine>,
    peer: String,
}

impl Online {
    fn new(engine: &Arc<Engine>, peer: &str) -> Online {
        *engine.state().online.entry(peer.to_string()).or_default() += 1;
        engine.bump();
        Online { engine: engine.clone(), peer: peer.to_string() }
    }
}

impl Drop for Online {
    fn drop(&mut self) {
        let mut st = self.engine.state();
        if let Some(n) = st.online.get_mut(&self.peer) {
            *n -= 1;
            if *n == 0 {
                st.online.remove(&self.peer);
            }
        }
        // Anything not confirmed is sent again. The receiver ignores repeats.
        if st.store.config.role != Role::Receiver {
            for i in &mut st.store.queue.items {
                if i.status == Status::Sending {
                    i.status = Status::Waiting;
                }
            }
        }
        drop(st);
        self.engine.bump();
    }
}

async fn send(writer: &mut SecureWriter, msg: &Msg) -> Result<()> {
    timeout(SEND_TIMEOUT, writer.send(msg)).await?
}

async fn recv(conn: &mut Connection) -> Result<Msg> {
    timeout(SETUP_TIMEOUT, conn.reader.recv()).await?
}

fn with_port(addr: &str) -> String {
    let addr = addr.trim();
    if addr.contains(':') {
        addr.to_string()
    } else {
        format!("{addr}:{DEFAULT_PORT}")
    }
}

fn id_a() -> Identity {
    Identity::new(b"link-relay sender")
}

fn id_b() -> Identity {
    Identity::new(b"link-relay receiver")
}

/// Proves knowledge of the code on this very connection. Someone sitting in the
/// middle has two connections with different hashes, so can't pass it along.
fn proof(key: &[u8], side: &str, conn: &Connection) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length works");
    mac.update(side.as_bytes());
    mac.update(&conn.handshake_hash);
    mac
}

async fn pair_as_sender(stream: TcpStream, private: &[u8], name: &str, code: &str) -> Result<Peer> {
    let mut conn = secure::connect(stream, private, None).await?;
    conn.writer.send(&Msg::Hello { protocol: PROTOCOL, name: name.into(), pairing: true }).await?;
    let (spake_a, start) = Spake2::<Ed25519Group>::start_a(&Password::new(code), &id_a(), &id_b());
    conn.writer.send(&Msg::PairStart { spake: B64.encode(start) }).await?;
    let (spake, confirm) = match conn.reader.recv().await? {
        Msg::PairReply { spake, confirm } => (spake, confirm),
        Msg::Reject { reason } => bail!(reason),
        _ => bail!("Unexpected message"),
    };
    let key = spake_a.finish(&B64.decode(spake)?).map_err(|e| anyhow!("Pairing failed: {e:?}"))?;
    proof(&key, "receiver", &conn)
        .verify_slice(&B64.decode(confirm)?)
        .map_err(|_| anyhow!("That code doesn't match. Check the server and try again."))?;
    let confirm = B64.encode(proof(&key, "sender", &conn).finalize().into_bytes());
    conn.writer.send(&Msg::PairConfirm { confirm }).await?;
    match conn.reader.recv().await? {
        Msg::PairDone { name } => Ok(Peer { key: B64.encode(&conn.remote_key), name, last_addr: None }),
        _ => bail!("Unexpected message"),
    }
}
