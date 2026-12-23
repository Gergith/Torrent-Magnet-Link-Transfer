# Link Relay

Click a magnet link or .torrent file on one computer and it opens on another one on your home network.

Install the same app on both computers and choose what each one does:

- **Send links**: your laptop. Link Relay becomes the default app for magnet links and .torrent files, and passes them on instead of opening them.
- **Receive and open links**: the computer with your torrent app. Links open there as if you had clicked them.

If the other computer isn't reachable, links wait in the queue and are sent when both are on the same network again.

## Install

Download the installer for your system from [Releases](../../releases/latest).

The installers aren't signed with a paid developer certificate, so both systems warn the first time:

- **Windows**: in the SmartScreen window choose *More info*, then *Run anyway*. When the firewall asks, allow Link Relay on private networks.
- **macOS**: drag the app to Applications, then right-click it and choose *Open*. On macOS 15 or later, open it once and then allow it in System Settings > Privacy & Security.

### Updates

Link Relay looks for a new version on this page's releases every few hours, and tells you when there is one. It installs only when you press *Update now*. Updates are signed, and one with a wrong signature is refused. The Linux .deb doesn't update itself; the AppImage does.

## Set up

1. On the receiving computer choose *Receive and open links*, then press *Show code*.
2. On the sending computer choose *Send links*, pick the other computer and type the code.
3. On the sending computer press *Make default*. Windows may open its settings so you can pick Link Relay yourself.
4. Turn on *Start when you log in* on both.

Most browsers download a .torrent when you click it. Open the downloaded file, or set the browser to always open that file type.

### Opening without a prompt

By default the receiver uses its default torrent app, which may ask before adding each torrent. In qBittorrent you can turn that dialog off in its options, or choose the qBittorrent program in Link Relay's settings and add the option `--skip-dialog=true`.

## Servers without a desktop

`link-relay-server` is the receiving half without a window. It runs on Linux, in Docker, and on a NAS that can run Docker, for both Intel/AMD and ARM. Your laptop uses the normal app.

### Docker

1. Save [compose.yml](packaging/server/compose.yml) in a new folder. It sets up Link Relay and qBittorrent side by side. If you already run qBittorrent, copy only the `link-relay` part, and give your qBittorrent the same `./watch:/watch` folder.
2. Set `PUID` and `PGID` to the user qBittorrent runs as, so that it can delete the files it has read.
3. Run `docker compose up -d`.
4. In qBittorrent's web page, open Tools > Options > Downloads, and add `/watch` under *Automatically add torrents from*. Choose *Default save location* next to it.
5. Run `docker exec link-relay link-relay-server pair`, then type the code on your laptop.

Link Relay leaves each link in the `watch` folder, and qBittorrent picks it up within a few seconds. Any torrent app that reads `.torrent` and `.magnet` files from a folder works.

The setup uses Docker's host network so that your laptop can find the server by itself. Without it, publish port 47126, and on the laptop choose *Enter an IP address instead* and type the server's address. The address shown with the code is then Docker's own, so don't use that one.

### Linux

Download `link-relay-server` for your processor from [Releases](../../releases/latest), then:

```
tar -xzf link-relay-server-*.tar.gz
sudo install link-relay-server /usr/local/bin/
sudo cp link-relay-server.service /etc/systemd/system/
sudo nano /etc/systemd/system/link-relay-server.service   # set User
sudo systemctl enable --now link-relay-server
sudo LINK_RELAY_DATA=/var/lib/link-relay-server link-relay-server pair
```

The service hands links to `qbittorrent-nox`, which passes them to the copy that is already running, so both must run as the same user. To use a watched folder instead, change the `ExecStart` line as the file shows. If the server has a firewall, allow TCP port 47126, and UDP port 5353 for finding it.

### Commands

| Command | What it does |
| --- | --- |
| `pair` | Shows a code to type on the sending computer |
| `status` | Shows what the server is doing and which computers are paired |
| `list` | Shows the links that have arrived |
| `retry 2` | Opens number 2 in the list again |
| `remove 2` or `remove --opened` | Removes links from the list on both computers |
| `unpair "My laptop"` | Forgets a computer |

`link-relay-server run --help` lists the settings, each of which can also be an environment variable.

## How it works

- `crates/core` has everything except the window: pairing, discovery, transfer, the queue and opening links. It has no GUI dependency.
- `crates/server` is the version without a window, and `packaging/server` its Docker and systemd files.
- `src-tauri` is the desktop app (Tauri 2). `ui` is its window, in plain HTML and JavaScript.

The receiver announces itself with mDNS and listens on TCP port 47126. Connections are encrypted (Noise XX) and only paired computers are accepted. Pairing uses the 6-digit code through SPAKE2, so the code can't be worked out by listening in, and five wrong tries cancel it.

Both ends check that each item really is a magnet link or a torrent file. Links are passed to programs as a single argument, never through a shell.

Removing an item from the list on one end removes it on the other. It doesn't touch the torrent in your torrent app or a .torrent file saved to your own folder.

## Develop

Needs [Rust](https://rustup.rs), Node, and Tauri's [system packages](https://v2.tauri.app/start/prerequisites/).

```
npm install
npm run tauri dev
cargo test -p linkrelay-core -p link-relay-server
```

Set `LINK_RELAY_DATA_DIR` to keep a test copy's data separate.

### Release a version

1. Change `version` in the root `Cargo.toml` and commit it to `main`.
2. Open the [Release workflow](../../actions/workflows/release.yml) and press *Run workflow*.

It builds, tries and signs the installers, then publishes them, along with the server programs and the Docker image. It needs the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. If that key is lost, installed copies can no longer update themselves.

## License

[MIT](LICENSE)
