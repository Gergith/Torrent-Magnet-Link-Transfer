//! Two engines talking over real sockets, with a fake torrent app.

use linkrelay_core::*;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAGNET: &str = "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&dn=Test";

#[derive(Clone, Default)]
struct FakeApp {
    opened: Arc<Mutex<Vec<String>>>,
    fail: Arc<Mutex<bool>>,
}

impl Opener for FakeApp {
    fn open(&self, target: OpenTarget<'_>, _app: Option<&App>) -> anyhow::Result<()> {
        if *self.fail.lock().unwrap() {
            anyhow::bail!("no torrent app");
        }
        self.opened.lock().unwrap().push(match target {
            OpenTarget::Magnet(m) => m.to_string(),
            OpenTarget::TorrentFile(p) => {
                assert!(p.exists() && p.extension().unwrap() == "torrent");
                p.display().to_string()
            }
        });
        Ok(())
    }
}

struct Pc {
    engine: Arc<Engine>,
    app: FakeApp,
    dir: tempfile::TempDir,
}

fn pc(role: Role, port: u16) -> Pc {
    let dir = tempfile::tempdir().unwrap();
    let app = FakeApp::default();
    let engine = Engine::new(dir.path(), &format!("{role:?}"), port, Box::new(app.clone())).unwrap();
    engine.set_role(role).unwrap();
    Pc { engine, app, dir }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..300 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for: {what}");
}

async fn addr(rx: &Pc) -> Vec<String> {
    until("listening", || rx.engine.snapshot().port.is_some()).await;
    vec![format!("127.0.0.1:{}", rx.engine.snapshot().port.unwrap())]
}

async fn paired(port: u16) -> (Pc, Pc) {
    let (tx, rx) = (pc(Role::Sender, 0), pc(Role::Receiver, port));
    let at = addr(&rx).await;
    let code = rx.engine.open_pairing().unwrap();
    tx.engine.pair(&at, &code).await.unwrap();
    until("online", || online(&tx) && online(&rx)).await;
    (tx, rx)
}

fn online(p: &Pc) -> bool {
    p.engine.snapshot().peers.iter().any(|p| p.online)
}

fn status(p: &Pc) -> Vec<Status> {
    p.engine.snapshot().items.iter().map(|i| i.status).collect()
}

fn torrent(dir: &Path, name: &str, padding: usize) -> String {
    let path = dir.join("x.torrent");
    let mut b = format!("d4:infod4:name{}:{name}6:pieces{padding}:", name.len()).into_bytes();
    b.extend(vec![0xff; padding]);
    b.extend(b"ee");
    std::fs::write(&path, b).unwrap();
    path.display().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_opens_and_syncs_deletes() {
    let (tx, rx) = paired(0).await;
    tx.engine.handle_os_argument(MAGNET).unwrap();
    tx.engine.handle_os_argument(MAGNET).unwrap(); // double click
    until("opened on both", || status(&tx) == [Status::Opened] && status(&rx) == [Status::Opened]).await;
    assert_eq!(*rx.app.opened.lock().unwrap(), [MAGNET]);
    assert!(tx.app.opened.lock().unwrap().is_empty(), "nothing may open on the sender");

    // A large torrent, saved to a chosen folder.
    let folder = tempfile::tempdir().unwrap();
    rx.engine.set_save_folder(Some(folder.path().into())).unwrap();
    let file = torrent(tx.dir.path(), "../evil", 5_000_000);
    tx.engine.handle_os_argument(&file).unwrap();
    until("torrent opened", || status(&tx) == [Status::Opened; 2]).await;
    let saved = folder.path().join("_evil.torrent");
    assert_eq!(std::fs::read(saved).unwrap(), std::fs::read(&file).unwrap());

    // Delete one from each end.
    let ids: Vec<_> = tx.engine.snapshot().items.iter().map(|i| i.id.clone()).collect();
    tx.engine.delete(&ids[..1]).unwrap();
    rx.engine.delete(&ids[1..]).unwrap();
    until("both empty", || status(&tx).is_empty() && status(&rx).is_empty()).await;
    assert!(folder.path().join("_evil.torrent").exists(), "the user's copy stays");
}

#[tokio::test(flavor = "multi_thread")]
async fn queues_while_away_and_survives_restart() {
    let (tx, rx) = paired(0).await;
    let port = rx.engine.snapshot().port.unwrap();
    let rx_dir = rx.dir;
    // The receiver goes away. Role Unset stops its tasks without losing data.
    let key = std::fs::read(rx_dir.path().join("config.json")).unwrap();
    rx.engine.set_role(Role::Unset).unwrap();
    std::fs::write(rx_dir.path().join("config.json"), key).unwrap();
    until("offline", || !online(&tx)).await;

    tx.engine.handle_os_argument(MAGNET).unwrap();
    let file = torrent(tx.dir.path(), "away", 10);
    tx.engine.handle_os_argument(&file).unwrap();
    std::fs::remove_file(&file).unwrap(); // the browser's copy may be cleaned up
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(status(&tx), [Status::Waiting; 2]);

    // The sender restarts too, from disk.
    let copy = tempfile::tempdir().unwrap();
    tx.engine.set_name("keep").ok();
    copy_dir(tx.dir.path(), copy.path());
    tx.engine.set_role(Role::Unset).unwrap();
    let tx2 = Engine::new(copy.path(), "x", 0, Box::new(FakeApp::default())).unwrap();
    assert_eq!(tx2.snapshot().items.len(), 2);
    tx2.start();

    let app = FakeApp::default();
    let rx2 = Engine::new(rx_dir.path(), "x", port, Box::new(app.clone())).unwrap();
    rx2.start();
    until("delivered", || tx2.snapshot().items.iter().all(|i| i.status == Status::Opened)).await;
    assert_eq!(app.opened.lock().unwrap().len(), 2);
    assert_eq!(app.opened.lock().unwrap()[0], MAGNET, "oldest first");
}

fn copy_dir(from: &Path, to: &Path) {
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let dest = to.join(e.file_name());
        if e.path().is_dir() {
            std::fs::create_dir_all(&dest).unwrap();
            copy_dir(&e.path(), &dest);
        } else {
            std::fs::copy(e.path(), dest).unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_items_can_be_retried_from_the_sender() {
    let (tx, rx) = paired(0).await;
    *rx.app.fail.lock().unwrap() = true;
    tx.engine.handle_os_argument(MAGNET).unwrap();
    until("failed", || status(&tx) == [Status::Failed]).await;
    let item = tx.engine.snapshot().items[0].clone();
    assert_eq!(item.error.as_deref(), Some("no torrent app"));
    // Failing twice in a row must still answer the second request.
    tx.engine.retry(&item.id).unwrap();
    until("failed again", || {
        let i = &tx.engine.snapshot().items[0];
        i.status == Status::Failed && !i.reopen
    })
    .await;
    *rx.app.fail.lock().unwrap() = false;
    tx.engine.retry(&item.id).unwrap();
    until("opened", || status(&tx) == [Status::Opened]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn pairing_needs_the_right_code() {
    let (tx, rx) = (pc(Role::Sender, 0), pc(Role::Receiver, 0));
    let at = addr(&rx).await;
    assert!(tx.engine.pair(&at, "123456").await.is_err(), "no code shown");
    let code = rx.engine.open_pairing().unwrap();
    let wrong = if code == "000000" { "000001" } else { "000000" };
    for _ in 0..5 {
        let e = tx.engine.pair(&at, wrong).await.unwrap_err().to_string();
        assert!(e.contains("doesn't match"), "{e}");
    }
    assert!(tx.engine.pair(&at, &code).await.is_err(), "too many guesses");
    assert!(rx.engine.snapshot().peers.is_empty() && tx.engine.snapshot().peers.is_empty());
    let code = rx.engine.open_pairing().unwrap();
    tx.engine.pair(&at, &code).await.unwrap();
    assert!(rx.engine.snapshot().pairing_code.is_none(), "a code works once");
}

#[tokio::test(flavor = "multi_thread")]
async fn removed_sender_is_refused() {
    let (tx, rx) = paired(0).await;
    let key = rx.engine.snapshot().peers[0].key.clone();
    let port = rx.engine.snapshot().port;
    rx.engine.unpair(&key).unwrap();
    until("offline", || !online(&tx)).await;
    tx.engine.handle_os_argument(MAGNET).unwrap();
    if rx.engine.snapshot().port == port {
        until("told why", || tx.engine.snapshot().problem.is_some()).await;
    }
    assert_eq!(status(&tx), [Status::Waiting]);
    assert!(rx.engine.snapshot().items.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn receiver_that_is_its_own_default_app_does_not_loop() {
    let (tx, rx) = paired(0).await;
    tx.engine.handle_os_argument(MAGNET).unwrap();
    until("opened", || status(&rx) == [Status::Opened]).await;
    // The "default app" turns out to be us.
    assert!(rx.engine.handle_os_argument(MAGNET).is_err());
    until("reported", || status(&tx) == [Status::Failed]).await;
    assert_eq!(rx.app.opened.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn each_role_remembers_its_pairing_and_list() {
    let (tx, rx) = paired(0).await;
    tx.engine.handle_os_argument(MAGNET).unwrap();
    until("opened", || status(&tx) == [Status::Opened]).await;

    // The sender becomes a receiver for a while.
    tx.engine.set_role(Role::Receiver).unwrap();
    until("gone", || !online(&rx)).await;
    assert!(tx.engine.snapshot().peers.is_empty());
    assert!(status(&tx).is_empty(), "links it sent are not links it received");
    let third = pc(Role::Sender, 0);
    let code = tx.engine.open_pairing().unwrap();
    third.engine.pair(&addr(&tx).await, &code).await.unwrap();
    third.engine.handle_os_argument(MAGNET).unwrap();
    until("opened here", || status(&tx) == [Status::Opened]).await;
    assert_eq!(tx.app.opened.lock().unwrap().len(), 1);

    // Back again: connected without a code, with its own list.
    tx.engine.set_role(Role::Sender).unwrap();
    until("connected again", || online(&tx) && online(&rx)).await;
    assert_eq!(tx.engine.snapshot().peers[0].name, "Receiver");
    let id = tx.engine.snapshot().items[0].id.clone();
    tx.engine.delete(&[id]).unwrap();
    until("deleted on both", || status(&tx).is_empty() && status(&rx).is_empty()).await;

    // Forgetting is for good, and leaves the other role alone.
    let key = tx.engine.snapshot().peers[0].key.clone();
    tx.engine.unpair(&key).unwrap();
    tx.engine.set_role(Role::Receiver).unwrap();
    assert_eq!(tx.engine.snapshot().peers[0].name, "Sender");
    assert_eq!(status(&tx), [Status::Opened]);
    tx.engine.set_role(Role::Sender).unwrap();
    assert!(tx.engine.snapshot().peers.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn client_can_open_its_links_itself() {
    let tx = pc(Role::Sender, 0);
    tx.engine.handle_os_argument(MAGNET).unwrap();
    tx.engine.handle_os_argument(&torrent(tx.dir.path(), "local", 10)).unwrap();
    for item in tx.engine.snapshot().items {
        tx.engine.open_here(&item.id).unwrap();
    }
    let opened = tx.app.opened.lock().unwrap().clone();
    assert!(opened.len() == 2 && opened.contains(&MAGNET.to_string()));
    assert_eq!(status(&tx), [Status::Waiting; 2], "still sent to the server later");
}

#[tokio::test(flavor = "multi_thread")]
async fn clears_opened_links_by_itself() {
    let (tx, rx) = paired(0).await;
    *rx.app.fail.lock().unwrap() = true;
    tx.engine.handle_os_argument(&torrent(tx.dir.path(), "broken", 10)).unwrap();
    until("failed", || status(&tx) == [Status::Failed]).await;
    *rx.app.fail.lock().unwrap() = false;
    tx.engine.handle_os_argument(MAGNET).unwrap();
    until("opened", || status(&tx) == [Status::Opened, Status::Failed]).await;

    tx.engine.set_clear_after(Some(3600)).unwrap();
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(status(&tx).len(), 2, "too early to clear");

    tx.engine.set_clear_after(Some(1)).unwrap();
    until("cleared on both", || status(&tx) == [Status::Failed] && status(&rx) == [Status::Failed]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_new_files_from_a_folder() {
    let (tx, rx) = paired(0).await;
    let downloads = tempfile::tempdir().unwrap();
    let make = |name: &str| {
        let made = torrent(tx.dir.path(), name, 10);
        let file = downloads.path().join(format!("{name}.torrent"));
        std::fs::rename(made, &file).unwrap();
        file
    };
    let old = make("old");
    let mut settings = Intake { on: true, folder: Some(downloads.path().into()), ..Default::default() };
    tx.engine.set_intake(settings.clone()).unwrap();

    // Kept: only the new one is sent, and removing it leaves the file.
    let kept = make("kept");
    std::fs::write(downloads.path().join("broken.torrent"), "not one").unwrap();
    until("sent", || status(&tx) == [Status::Opened]).await;
    assert_eq!(tx.engine.snapshot().items[0].name, "kept");
    // The browser opening it as well doesn't send it twice.
    tx.engine.handle_os_argument(&kept.display().to_string()).unwrap();
    assert_eq!(status(&tx).len(), 1);
    let id = tx.engine.snapshot().items[0].id.clone();
    tx.engine.delete(&[id]).unwrap();
    until("gone from both", || status(&rx).is_empty()).await;
    assert!(kept.exists());

    // Deleted at the end, here from the server's side.
    settings.delete_on_remove = true;
    tx.engine.set_intake(settings.clone()).unwrap();
    let end = make("end");
    until("sent", || status(&rx) == [Status::Opened]).await;
    assert!(end.exists());
    let id = rx.engine.snapshot().items[0].id.clone();
    rx.engine.delete(&[id]).unwrap();
    until("file deleted", || !end.exists()).await;

    // Deleted at the start. The server still gets it.
    settings.delete_on_add = true;
    tx.engine.set_intake(settings.clone()).unwrap();
    let start = make("start");
    until("file deleted", || !start.exists()).await;
    until("still sent", || status(&rx) == [Status::Opened]).await;

    // A file that changed since isn't ours to delete.
    settings.delete_on_add = false;
    tx.engine.set_intake(settings).unwrap();
    let edited = make("edited");
    until("listed", || status(&tx).len() == 2).await;
    std::fs::write(&edited, "something else").unwrap();
    let id = tx.engine.snapshot().items[0].id.clone();
    tx.engine.delete(&[id]).unwrap();
    assert!(edited.exists() && old.exists() && kept.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_server_keeps_its_port_when_it_restarts() {
    let port = std::net::TcpListener::bind("0.0.0.0:0").unwrap().local_addr().unwrap().port();
    let rx = pc(Role::Receiver, port);
    for n in 0..30 {
        addr(&rx).await;
        assert_eq!(rx.engine.snapshot().port, Some(port), "after {n} restarts");
        rx.engine.set_name(&format!("Server {n}")).unwrap();
    }
}
