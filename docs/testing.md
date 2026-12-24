# What has been tested

Torrent Link Relay is young, and it was written by Claude, an AI, with Gergith directing and testing it. This page shows what has been tried, by whom, and what hasn't.

- **Person**: Gergith, on real computers at home.
- **Claude**: by hand, on Linux in a cloud machine, with the real app and the real qBittorrent.
- **Automatic**: GitHub's own machines, before every release. A failure stops the release.

✅ means it worked. A dash means nobody has tried it that way yet.

Last updated for version 0.7.0.

## Systems

| System | Person | Claude | Automatic |
| --- | --- | --- | --- |
| Client on macOS 12 Monterey | ✅ | – | – |
| Client on a newer macOS | – | – | ✅ Starts and queues links, but doesn't send them |
| Client on Windows | – | – | ✅ Installs, starts and queues a magnet link, but doesn't send it |
| Client on Linux | – | ✅ | – |
| Server on Windows 10 with qBittorrent | ✅ | – | – |
| Server on Windows 11 | – | – | – |
| Server on macOS | – | – | – |
| Server on Linux with qBittorrent | – | ✅ | – |
| Headless server on Linux, Intel/AMD | – | ✅ | ✅ |
| Headless server on Linux, ARM | – | – | ✅ |
| Headless server in Docker, next to qBittorrent | – | ✅ | ✅ Starts, but without qBittorrent |
| Headless server as a Linux system service | – | – | – |
| Headless server on a NAS | – | – | – |
| Torrent apps other than qBittorrent | – | – | – |

## Features

The automatic tests here run a client and a server together on one machine, without their windows, and with a stand-in for the torrent app.

| Feature | Person | Claude | Automatic |
| --- | --- | --- | --- |
| Pairing with a code | ✅ | ✅ | ✅ |
| Refusing a wrong code or an unpaired client | – | – | ✅ |
| Sending links to the server and opening them | ✅ | ✅ | ✅ |
| Sending .torrent files and opening them | – | ✅ | ✅ |
| Queueing while the server can't be reached, then sending | – | – | ✅ |
| Keeping the queue after a restart | – | – | ✅ |
| Removing links on both ends | – | ✅ | ✅ |
| Clearing opened links by itself | – | ✅ | ✅ |
| Trying a failed link again | – | – | ✅ |
| Opening a link on the client too ("Open here") | – | ✅ | ✅ |
| Saving .torrent files to a folder | – | – | ✅ |
| Sending new .torrent files from a watched folder | – | ✅ Linux | ✅ |
| Deleting those files, at either point | – | ✅ Linux, to the Trash | ✅ |
| Notifications | – | ✅ Linux | – |
| Switching between client and server | – | – | ✅ |
| Updating from inside the app | ✅ macOS and Windows | ✅ Linux | – |
| Updating automatically | ✅ macOS and Windows | ✅ Linux | – |
| Updating from Link Relay 0.6.0 to the new name, without a second copy | – | – | ✅ Windows and Linux packages. On macOS, only the renaming |
| Window that fits its contents | – | ✅ Linux | – |
| Refusing an update that was tampered with | – | ✅ Linux | – |
| Handing links to qBittorrent by command (headless) | – | ✅ | ✅ |
| Handing links to qBittorrent by watched folder (headless) | – | ✅ | ✅ |

## Help fill in the gaps

Tried something that has a dash? [Open an issue](../../../issues) and say which system and version you used, and whether it worked.
