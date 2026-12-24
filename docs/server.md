# Torrent Link Relay on a headless server

`torrent-link-relay-server` is the server without a window. It runs on Linux, in Docker, and on a NAS that can run Docker, for both Intel/AMD and ARM. The client uses the normal app.

## Docker

1. Save [compose.yml](../packaging/server/compose.yml) in a new folder. It sets up Torrent Link Relay and qBittorrent side by side. If you already run qBittorrent, copy only the `torrent-link-relay` part, and give your qBittorrent the same `./watch:/watch` folder.
2. Set `PUID` and `PGID` to the user qBittorrent runs as, so that it can delete the files it has read.
3. Run `docker compose up -d`.
4. In qBittorrent's web page, open Tools > Options > Downloads, and add `/watch` under *Automatically add torrents from*. Choose *Default save location* next to it.
5. Run `docker exec torrent-link-relay torrent-link-relay-server pair`, then type the code on the client.

Torrent Link Relay leaves each link in the `watch` folder, and qBittorrent picks it up within a few seconds. Any torrent app that reads `.torrent` and `.magnet` files from a folder works.

The setup uses Docker's host network so that the client can find the server by itself. Without it, publish port 47126, and on the client choose *Enter an IP address instead* and type the server's address. The address shown with the code is then Docker's own, so don't use that one.

## Linux

Download `torrent-link-relay-server` for your processor from [Releases](../../../releases/latest), then:

```
tar -xzf torrent-link-relay-server-*.tar.gz
sudo install torrent-link-relay-server /usr/local/bin/
sudo cp torrent-link-relay-server.service /etc/systemd/system/
sudo nano /etc/systemd/system/torrent-link-relay-server.service   # set User
sudo systemctl enable --now torrent-link-relay-server
sudo TORRENT_LINK_RELAY_DATA=/var/lib/torrent-link-relay-server torrent-link-relay-server pair
```

The service hands links to `qbittorrent-nox`, which passes them to the copy that is already running, so both must run as the same user. To use a watched folder instead, change the `ExecStart` line as the file shows. If the server has a firewall, allow TCP port 47126, and UDP port 5353 for finding it.

## Commands

| Command | What it does |
| --- | --- |
| `pair` | Shows a code to type on the client |
| `status` | Shows what the server is doing and which clients are paired |
| `list` | Shows the links that have arrived |
| `retry 2` | Opens number 2 in the list again |
| `remove 2` or `remove --opened` | Removes links from the list on the client too |
| `unpair "Office PC"` | Forgets a client |

`torrent-link-relay-server run --help` lists the settings, each of which can also be an environment variable.

## Updating

- **Docker**: `docker compose pull && docker compose up -d`
- **Linux**: download the new version, repeat the `install` step, then run `sudo systemctl restart torrent-link-relay-server`

The pairing and the list stay.
