# Changelog

What changed in each version of Torrent Link Relay, called Link Relay up to 0.6.0. The app shows this list too, under Settings, About, *What's new*.

## 0.7.0 (2026-12-24)

- Link Relay is now called Torrent Link Relay. An update keeps your pairing, list and settings. On Windows, the firewall may ask you to allow it once more.
- The headless server is now `torrent-link-relay-server`, also as a Docker image, and its settings start with `TORRENT_LINK_RELAY_`. If you run it, set it up again from the guide.
- Opened links can clear themselves from the list, once opened or after a day, a week or a month. Choose it in Settings.
- The server keeps its usual port after it restarts or is renamed. Sometimes it took another one, so pairing by IP address failed.
- The app is now licensed under the AGPLv3 instead of the MIT license.

## 0.6.0 (2026-12-23)

- The client can watch a folder, such as Downloads, and send new .torrent files by itself. It can delete each file once it's in the list, or when you remove it from the list. Deleted files go to the Trash.
- Notifications tell you when links are opened, waiting or failed.
- "What's new" in the About box, and a note after each update.
- Settings and the GitHub page are in the tray menu, and the GitHub page is in the About box.
- The window fits its contents, up to 85% of the screen's height. Resize it yourself and it keeps your size.

## 0.5.1 (2026-12-23)

- The logo is on the main page, along with whether the computer is the client or the server.
- Switching between client and server remembers the pairing and the list for each, until you press *Forget*.
- *Open here* opens a link on the client as well.
- *Auto update* installs new versions when you're not using the window.
- Pairing starts by itself once the code is complete.
- The version and updates are in a new About box in Settings.
- The app says "client" and "server" everywhere.

## 0.5.0 (2026-12-23)

- A headless server for Linux, Docker and NAS devices.

## 0.4.1 (2026-12-23)

- The version is shown in Settings.

## 0.4.0 (2026-12-23)

- The first public release.
- Link Relay can update itself. Updates are signed, and one with a wrong signature is refused.

## Before the first release

- 0.3.0: a new icon, mirrored on the server.
- 0.2.0: the version in the title bar, and the Mac window in Cmd-Tab.
- 0.1.0: magnet links and .torrent files sent from one computer to another over the home network, with pairing by code, a queue for when the server can't be reached, and one list on both computers. The IP address is shown under the pairing code.
