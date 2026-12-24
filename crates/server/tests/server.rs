//! Runs the real program and sends links to it from a real sender.
#![cfg(unix)]

use linkrelay_core::*;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::time::Duration;

const MAGNET: &str = "magnet:?xt=urn:btih:c12fe1c06bba254a9dc9f519b335aa7c1367a88a&dn=Test";

struct Server {
    process: Child,
    data: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn program(data: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_torrent-link-relay-server"));
    c.env("TORRENT_LINK_RELAY_DATA", data);
    c
}

impl Server {
    fn start(options: &[&str]) -> Server {
        let data = tempfile::tempdir().unwrap();
        let process = Self::spawn(data.path(), options);
        Server { process, data }
    }

    fn spawn(data: &Path, options: &[&str]) -> Child {
        let child = program(data).args(["run", "--port", "0", "--name", "Test server"]).args(options).spawn().unwrap();
        for _ in 0..200 {
            let out = program(data).arg("status").output().unwrap();
            if String::from_utf8_lossy(&out.stdout).contains("Receiving on port") {
                return child;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("the server did not start");
    }

    fn try_run(&self, args: &[&str]) -> Output {
        program(self.data.path()).args(args).output().unwrap()
    }

    fn run(&self, args: &[&str]) -> String {
        let out = self.try_run(args);
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    fn address(&self) -> String {
        let status = self.run(&["status"]);
        let port = status.split("port ").nth(1).unwrap().split(',').next().unwrap();
        format!("127.0.0.1:{port}")
    }

    /// Pairs through the `pair` command, as a person would.
    async fn pair(&self) -> (Arc<Engine>, tempfile::TempDir) {
        use std::io::{BufRead, BufReader, Read};
        let mut pairing =
            program(self.data.path()).arg("pair").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let mut out = BufReader::new(pairing.stdout.take().unwrap());
        let mut first = String::new();
        out.read_line(&mut first).unwrap();
        let code: String = first.chars().filter(char::is_ascii_digit).collect();
        assert_eq!(code.len(), 6, "{first}");

        let dir = tempfile::tempdir().unwrap();
        let sender = Engine::new(dir.path(), "Laptop", 0, Box::new(DefaultAppOpener)).unwrap();
        sender.set_role(Role::Sender).unwrap();
        sender.pair(&[self.address()], &code).await.unwrap();
        assert!(pairing.wait().unwrap().success());
        let mut rest = String::new();
        out.read_to_string(&mut rest).unwrap();
        assert!(rest.contains("Paired with Laptop"), "{rest}");
        (sender, dir)
    }
}

async fn until(what: &str, f: impl Fn() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for: {what}");
}

fn all(sender: &Engine, status: Status, count: usize) -> bool {
    let items = sender.snapshot().items;
    items.len() == count && items.iter().all(|i| i.status == status)
}

#[tokio::test(flavor = "multi_thread")]
async fn watch_folder_and_the_commands() {
    let watch = tempfile::tempdir().unwrap();
    let folder = watch.path().to_str().unwrap();
    let mut server = Server::start(&["--watch-folder", folder]);
    let (sender, dir) = server.pair().await;

    let torrent = dir.path().join("x.torrent");
    std::fs::write(&torrent, "d4:infod4:name5:Movieee").unwrap();
    sender.handle_os_argument(MAGNET).unwrap();
    sender.handle_os_argument(torrent.to_str().unwrap()).unwrap();
    until("both handed over", || all(&sender, Status::Opened, 2)).await;
    assert_eq!(std::fs::read_to_string(watch.path().join("Test.magnet")).unwrap().trim(), MAGNET);
    assert_eq!(std::fs::read(watch.path().join("Movie.torrent")).unwrap(), std::fs::read(&torrent).unwrap());
    assert!(server.run(&["status"]).contains("2 files are not picked up yet"));

    // Oldest first, so the numbers stay put when more links arrive.
    let list = server.run(&["list"]);
    assert!(list.find("Test").unwrap() < list.find("Movie").unwrap(), "{list}");
    server.run(&["remove", "1"]);
    until("removed on the sender", || all(&sender, Status::Opened, 1)).await;
    assert!(!server.try_run(&["remove", "9"]).status.success());

    // Asked to stop the way systemd and Docker do, then started again.
    Command::new("kill").arg(server.process.id().to_string()).status().unwrap();
    assert!(server.process.wait().unwrap().success());
    assert!(!server.try_run(&["status"]).status.success());
    server.process = Server::spawn(server.data.path(), &["--watch-folder", folder]);
    let status = server.run(&["status"]);
    assert!(status.contains("Laptop") && status.contains("1 in the list"), "{status}");

    server.run(&["remove", "--opened"]);
    assert!(server.run(&["list"]).contains("Nothing has arrived"));
    server.run(&["unpair", "Laptop"]);
    assert!(server.run(&["status"]).contains("No client is paired"));
}

#[tokio::test(flavor = "multi_thread")]
async fn command_failures_can_be_retried() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let log = dir.path().join("log");
    let server = Server::start(&["--command", &format!("{} --quiet", app.display())]);
    let (sender, _dir) = server.pair().await;

    sender.handle_os_argument(MAGNET).unwrap();
    until("failed", || all(&sender, Status::Failed, 1)).await;
    assert!(server.run(&["list"]).contains("failed"));

    std::fs::write(&app, format!("#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\n", log.display())).unwrap();
    std::fs::set_permissions(&app, PermissionsExt::from_mode(0o755)).unwrap();
    server.run(&["retry", "1"]);
    until("opened", || all(&sender, Status::Opened, 1)).await;
    assert_eq!(std::fs::read_to_string(&log).unwrap(), format!("--quiet\n{MAGNET}\n"));
}

#[test]
fn only_one_copy_per_data_folder() {
    let watch = tempfile::tempdir().unwrap();
    let server = Server::start(&["--watch-folder", watch.path().to_str().unwrap()]);
    let second = server.try_run(&["run", "--port", "0", "--watch-folder", "/tmp"]);
    assert!(!second.status.success());
    server.run(&["status"]); // the first still answers
}
