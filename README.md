<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="112" alt="">

# Torrent Link Relay

**Click a torrent link on one computer. It opens on another.**

[Download](../../releases/latest) · [Set up](#set-up) · [Headless server](docs/server.md) · [Report a problem](../../issues)

</div>

Do your torrents run on a different computer from the one you browse on? Do you want to line up torrents while you're out, and have them start on your server when you get home?

Torrent Link Relay connects two computers on your home network:

- The **client** is the computer you browse on. Click a magnet link or open a .torrent file there, and Torrent Link Relay sends it to the server.
- The **server** is the computer that runs your torrent app. Links open there as if you had clicked them on it.

Away from home, the client keeps your links in a queue. Nothing reaches the server or starts downloading until the client is back on your home network. Then the whole queue is sent by itself.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/client-and-server-dark.png">
  <img src="docs/images/client-and-server-light.png" alt="Two Torrent Link Relay windows. The client lists the links it sent, and the server lists the same links as they open.">
</picture>

- **Click as usual.** Torrent Link Relay becomes the default app for magnet links and .torrent files on the client.
- **Works with your torrent app.** Links open in whatever the server already uses, such as qBittorrent.
- **Queue links anywhere.** They wait on the client and are sent when it's back on your home network.
- **Sends downloaded .torrent files too.** The client can watch your Downloads folder and send new ones by itself.
- **One list on both computers.** See what arrived, open something again, or remove it from both.
- **Private.** Links go straight from the client to the server, encrypted. There is no account and no cloud service.
- **Windows, macOS and Linux**, in any combination, and [headless servers](docs/server.md).

Torrent Link Relay only passes links on. It doesn't download torrents itself.

## Download

Get the newest version from **[Releases](../../releases/latest)**, for both the client and the server:

| System | File to choose |
| --- | --- |
| Windows | `torrent-link-relay-…-windows-setup.exe` |
| macOS (Apple silicon and Intel) | `torrent-link-relay-…-mac.dmg` |
| Linux | `torrent-link-relay-…-linux.AppImage`, or `.deb` for Debian and Ubuntu |
| Headless server, Docker or NAS | See [Run it on a headless server](docs/server.md) |

### The first time you open it

Windows and macOS will warn you, because the installers aren't signed with a paid developer certificate.

- **Windows**: choose *More info*, then *Run anyway*. If the firewall asks, allow Torrent Link Relay on private networks.
- **macOS**: drag the app to Applications, then right-click it and choose *Open*. On macOS 15 or later, open it once, then allow it in System Settings > Privacy & Security.

After that, Torrent Link Relay tells you about new versions and installs one when you press *Update now*. To have it do that by itself, tick *Auto update* in Settings. The Linux .deb is the exception: download the new one yourself.

## Set up

1. **On the server**, choose *Server*, then press *Show code*.
2. **On the client**, choose *Client*, pick the server and type the code.
3. **On the client**, press *Make default*. Windows may open its settings so that you can choose Torrent Link Relay there.
4. **On both**, turn on *Start when you log in*.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/pairing-dark.png">
  <img src="docs/images/pairing-light.png" alt="Pairing. The server shows a 6-digit code and its IP address, and the code is typed on the client.">
</picture>

Now click a magnet link on the client. Most browsers download a .torrent file instead of opening it. Open the downloaded file, or turn on *Send new .torrent files by itself* in the client's settings.

## Questions

**The client can't find the server.**
Check that both are on the same network, that Torrent Link Relay is open on both, and that the server's firewall allows it. On the client you can also choose *Enter an IP address instead* and type the address shown under the code.

**Can torrents be added without a prompt?**
Yes. Turn the prompt off in your torrent app's options. If the server runs qBittorrent on Windows or Linux, you can instead choose the qBittorrent program in Torrent Link Relay's settings and add the option `--skip-dialog=true`.

**Can I keep the .torrent files?**
Yes. Choose a folder under *Save .torrent files to* in the server's settings.

**Can the list clear itself?**
Yes. Choose *Clear opened links* in Settings, on either computer. Opened links go right after opening, or after a day, a week or a month. Links that are waiting or failed always stay.

**Can it clean up my Downloads folder?**
Yes, if the client watches that folder. Torrent Link Relay can delete each .torrent file once it's in the list, or when you remove it from the list. The files go to the Trash or Recycle Bin.

**Can I start a download at home while I'm out?**
No. You can queue links from anywhere, but Torrent Link Relay only sends them over your home network, so downloads start after the client is home.

**Can a computer switch between client and server?**
Yes, in Settings. It remembers its pairing and list for each, until you press *Forget*.

**Can I open a link on the client instead?**
Yes, press *Open here* next to it. The first time, Torrent Link Relay asks which torrent app to use, since it's the default app itself. The link still goes to the server, unless you remove it first.

**What happens when I remove a link from the list?**
It disappears from both lists. The torrent in your torrent app stays, and so does a .torrent file saved to your folder.

## What has been tested

A person uses it with a client on macOS Monterey and a server on Windows 10 with qBittorrent. Claude has tested it on Linux, including the headless server and Docker, and automatic tests run before every release. Some combinations haven't been tried yet, such as a server on macOS or on a NAS.

[See the full chart](docs/testing.md) of what has been tested, how, and by whom.

## More

- [Run it on a headless server, in Docker or on a NAS](docs/server.md)
- [What changed in each version](CHANGELOG.md)
- [How it works, and how to build it](docs/development.md)

Something wrong, or an idea? [Open an issue](../../issues). Torrent Link Relay is written with the help of AI and tested on real computers.

## License

Copyright © 2026 Gergith. Torrent Link Relay is free software under the [GNU Affero General Public License, version 3](LICENSE). You can use, change and share it. If you share a changed version, or let people use one over a network, you have to offer them its source code under the same license.

Versions up to 0.6.0 were released under the MIT license.
