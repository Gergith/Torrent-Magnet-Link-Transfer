use crate::control::{receive, send, socket, Reply, Request, Sender, Status};
use crate::RunArgs;
use anyhow::{bail, ensure, Context, Result};
use linkrelay_core::opener::split_options;
use linkrelay_core::{App, DefaultAppOpener, Engine, Opener, Role, WatchFolder};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::BufReader;
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{signal, SignalKind};

struct Server {
    engine: Arc<Engine>,
    handing_over: String,
    watch_folder: Option<PathBuf>,
}

pub async fn run(data: &Path, args: RunArgs) -> Result<()> {
    let (app, opener, handing_over): (_, Box<dyn Opener>, _) = match (&args.watch_folder, &args.command) {
        (Some(folder), _) => {
            ensure!(folder.is_dir(), "The watch folder {} doesn't exist", folder.display());
            (None, Box::new(WatchFolder(folder.clone())), format!("leaving files in {}", folder.display()))
        }
        (None, Some(command)) => {
            let mut words = split_options(command).into_iter();
            let path = words.next().context("The command is empty")?;
            (Some(App { path, options: words.collect() }), Box::new(DefaultAppOpener), format!("running {command}"))
        }
        (None, None) => bail!("Choose --watch-folder or --command"),
    };

    std::fs::create_dir_all(data).with_context(|| format!("Can't create {}", data.display()))?;
    let listener = listen(&socket(data)).await?;

    let engine = Engine::new(data, args.name.as_deref().unwrap_or(&host_name()), args.port, opener)?;
    engine.set_open_with(app)?;
    engine.set_save_folder(args.save_folder)?;
    if let Some(name) = &args.name {
        engine.set_name(name)?;
    }
    engine.set_role(Role::Receiver)?;
    engine.start();
    log::info!("Torrent Link Relay {} is receiving, {handing_over}", env!("CARGO_PKG_VERSION"));
    if engine.snapshot().peers.is_empty() {
        log::info!("No client is paired yet. Run `torrent-link-relay-server pair` to show a code.");
    }

    let server = Arc::new(Server { engine, handing_over, watch_folder: args.watch_folder });
    tokio::spawn(log_changes(server.engine.clone()));

    // Without this, `docker stop` would wait and then kill us.
    let mut terminate = signal(SignalKind::terminate())?;
    loop {
        tokio::select! {
            _ = terminate.recv() => break,
            _ = tokio::signal::ctrl_c() => break,
            Ok((stream, _)) = listener.accept() => {
                let server = server.clone();
                tokio::spawn(async move {
                    if let Err(e) = server.answer(stream).await {
                        log::debug!("control: {e:#}");
                    }
                });
            }
        }
    }
    let _ = std::fs::remove_file(socket(data));
    log::info!("Stopped");
    Ok(())
}

async fn listen(path: &Path) -> Result<UnixListener> {
    if UnixStream::connect(path).await.is_ok() {
        bail!("Torrent Link Relay is already running with this data folder");
    }
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path).with_context(|| format!("Can't create {}", path.display()))?;
    std::fs::set_permissions(path, PermissionsExt::from_mode(0o600))?;
    Ok(listener)
}

impl Server {
    async fn answer(&self, stream: UnixStream) -> Result<()> {
        let mut stream = BufReader::new(stream);
        let request = tokio::time::timeout(Duration::from_secs(5), receive(&mut stream)).await??;
        let reply: Reply = self.act(request).map(|()| self.status()).map_err(|e| format!("{e:#}"));
        send(stream.get_mut(), &reply).await
    }

    fn act(&self, request: Request) -> Result<()> {
        match request {
            Request::Status => Ok(()),
            Request::OpenPairing => self.engine.open_pairing().map(drop),
            Request::ClosePairing => {
                self.engine.close_pairing();
                Ok(())
            }
            Request::Remove(ids) => self.engine.delete(&ids),
            Request::Retry(id) => self.engine.retry(&id),
            Request::Unpair(key) => self.engine.unpair(&key),
        }
    }

    fn status(&self) -> Status {
        let mut snap = self.engine.snapshot();
        snap.items.reverse();
        Status {
            version: env!("CARGO_PKG_VERSION").into(),
            name: snap.name,
            port: snap.port,
            handing_over: self.handing_over.clone(),
            not_taken: self.watch_folder.clone().map_or(0, |f| WatchFolder(f).waiting()),
            problem: snap.problem,
            senders: snap.peers.into_iter().map(|p| Sender { key: p.key, name: p.name, online: p.online }).collect(),
            pairing_code: snap.pairing_code,
            addresses: snap.addresses,
            items: snap.items,
        }
    }
}

/// Keeps a readable log, since there is no window to look at.
async fn log_changes(engine: Arc<Engine>) {
    use linkrelay_core::Status as S;
    let mut changed = engine.subscribe();
    let mut before = engine.snapshot();
    while changed.changed().await.is_ok() {
        let now = engine.snapshot();
        for item in &now.items {
            let old = before.items.iter().find(|i| i.id == item.id);
            if old.is_some_and(|o| o.status == item.status) {
                continue;
            }
            match (item.status, &item.error) {
                (S::Opened, _) => log::info!("Handed over: {}", item.name),
                (S::Failed, Some(e)) => log::warn!("Failed: {}: {e}", item.name),
                (S::Received, _) => log::info!("Received: {}", item.name),
                _ => {}
            }
        }
        for peer in &now.peers {
            let was = before.peers.iter().find(|p| p.key == peer.key);
            if was.is_none() {
                log::info!("Paired with {}", peer.name);
            }
            match (was.is_some_and(|p| p.online), peer.online) {
                (false, true) => log::info!("{} connected", peer.name),
                (true, false) => log::info!("{} disconnected", peer.name),
                _ => {}
            }
        }
        if let Some(p) = now.problem.as_ref().filter(|p| before.problem.as_ref() != Some(p)) {
            log::warn!("{p}");
        }
        before = now;
    }
}

fn host_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(|| {
            let out = std::process::Command::new("hostname").output().ok()?;
            String::from_utf8(out.stdout).ok()
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Torrent Link Relay server".into())
}
