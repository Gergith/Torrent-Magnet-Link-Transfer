# How Torrent Link Relay works and how to build it

## How it works

In the code, the client is the `Sender` role and the server is the `Receiver` role.

- `crates/core` has everything except the window: pairing, discovery, transfer, the queue and opening links. It has no GUI dependency.
- `crates/server` is the headless server, and `packaging/server` its Docker and systemd files.
- `src-tauri` is the desktop app (Tauri 2). `ui` is its window, in plain HTML and JavaScript.

The server announces itself with mDNS and listens on TCP port 47126. Connections are encrypted (Noise XX) and only paired computers are accepted. Pairing uses the 6-digit code through SPAKE2, so the code can't be worked out by listening in, and five wrong tries cancel it.

Both ends check that each item really is a magnet link or a torrent file. Links are passed to programs as a single argument, never through a shell.

Removing an item from the list on one end removes it on the other. It doesn't touch the torrent in your torrent app or a .torrent file saved to your own folder.

## Build it yourself

Needs [Rust](https://rustup.rs), Node, and Tauri's [system packages](https://v2.tauri.app/start/prerequisites/).

```
npm install
npm run tauri dev
cargo test -p linkrelay-core -p torrent-link-relay-server
```

Set `TORRENT_LINK_RELAY_DATA_DIR` to keep a test copy's data separate.

## Release a version

1. Run `scripts/set-version.sh 1.2.3`. It changes the version and redraws the README pictures, which show it. Drawing them needs [Playwright](https://playwright.dev) with Chromium.
2. Update [testing.md](testing.md) with anything newly tested, then commit it all to `main`.
3. Open the [Release workflow](../../../actions/workflows/release.yml) and press *Run workflow*.

It builds, tries and signs the installers, then publishes them, along with the server programs and the Docker image. It needs the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. If that key is lost, installed copies can no longer update themselves.
