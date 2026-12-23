# Link Relay on a server

`link-relay-server` is the receiving half without a window. It runs on Linux, in Docker, and on a NAS that can run Docker, for both Intel/AMD and ARM. Your laptop uses the normal app.

## Docker

1. Save [compose.yml](../packaging/server/compose.yml) in a new folder. It sets up Link Relay and qBittorrent side by side. If you already run qBittorrent, copy only the `link-relay` part, and give your qBittorrent the same `./watch:/watch` folder.
2. Set `PUID` and `PGID` to the user qBittorrent runs as, so that it can delete the files it has read.
3. Run `docker compose up -d`.
4. In qBittorrent's web page, open Tools > Options > Downloads, and add `/watch` under *Automatically add torrents from*. Choose *Default save location* next to it.
5. Run `docker exec link-relay link-relay-server pair`, then type the code on your laptop.

Link Relay leaves each link in the `watch` folder, and qBittorrent picks it up within a few seconds. Any torrent app that reads `.torrent` and `.magnet` files from a folder works.

The setup uses Docker's host network so that your laptop can find the server by itself. Without it, publish port 47126, and on the laptop choose *Enter an IP address instead* and type the server's address. The address shown with the code is then Docker's own, so don't use that one.

## Linux

Download `link-relay-server` for your processor from [Releases](../../../releases/latest), then:

```
tar -xzf link-relay-server-*.tar.gz
sudo install link-relay-server /usr/local/bin/
sudo cp link-relay-server.service /etc/systemd/system/
sudo nano /etc/systemd/system/link-relay-server.service   # set User
sudo systemctl enable --now link-relay-server
sudo LINK_RELAY_DATA=/var/lib/link-relay-server link-relay-server pair
```

The service hands links to `qbittorrent-nox`, which passes them to the copy that is already running, so both must run as the same user. To use a watched folder instead, change the `ExecStart` line as the file shows. If the server has a firewall, allow TCP port 47126, and UDP port 5353 for finding it.

## Commands

| Command | What it does |
| --- | --- |
| `pair` | Shows a code to type on the sending computer |
| `status` | Shows what the server is doing and which computers are paired |
| `list` | Shows the links that have arrived |
| `retry 2` | Opens number 2 in the list again |
| `remove 2` or `remove --opened` | Removes links from the list on both computers |
| `unpair "My laptop"` | Forgets a computer |

`link-relay-server run --help` lists the settings, each of which can also be an environment variable.

## Updating

- **Docker**: `docker compose pull && docker compose up -d`
- **Linux**: download the new version, repeat the `install` step, then run `sudo systemctl restart link-relay-server`

The pairing and the list stay.
