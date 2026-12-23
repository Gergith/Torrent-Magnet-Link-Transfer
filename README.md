<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="112" alt="">

# Link Relay

**Click a torrent link on your laptop. It opens on your other computer.**

[Download](../../releases/latest) · [Set up](#set-up) · [Run it on a server](docs/server.md) · [Report a problem](../../issues)

</div>

Do your torrents run on a different computer from the one you browse on? Link Relay takes the magnet links and .torrent files you click, and opens them in the torrent app on that other computer, over your home network.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/both-computers-dark.png">
  <img src="docs/images/both-computers-light.png" alt="Two Link Relay windows. The laptop lists the links it sent, and the other computer lists the same links as opened.">
</picture>

- **Click as usual.** Link Relay becomes the default app for magnet links and .torrent files on your laptop.
- **Works with your torrent app.** Links open in whatever the other computer already uses, such as qBittorrent.
- **Away from home? Links wait.** They're sent when both computers are on your home network again.
- **One list on both computers.** See what arrived, open something again, or remove it from both.
- **Private.** Links go straight from one computer to the other, encrypted. There is no account and no cloud service.
- **Windows, macOS and Linux**, in any combination, and [servers without a screen](docs/server.md).

Link Relay only passes links on. It doesn't download torrents itself.

## Download

Get the newest version from **[Releases](../../releases/latest)**, for both computers:

| System | File to choose |
| --- | --- |
| Windows | `link-relay-…-windows-setup.exe` |
| macOS (Apple silicon and Intel) | `link-relay-…-mac.dmg` |
| Linux | `link-relay-…-linux.AppImage`, or `.deb` for Debian and Ubuntu |
| Server or NAS | See [Run it on a server](docs/server.md) |

### The first time you open it

Windows and macOS will warn you, because the installers aren't signed with a paid developer certificate.

- **Windows**: choose *More info*, then *Run anyway*. If the firewall asks, allow Link Relay on private networks.
- **macOS**: drag the app to Applications, then right-click it and choose *Open*. On macOS 15 or later, open it once, then allow it in System Settings > Privacy & Security.

After that, Link Relay tells you about new versions and installs one when you press *Update now*. The Linux .deb is the exception: download the new one yourself.

## Set up

1. **On the computer with your torrent app**, choose *Receive and open links*, then press *Show code*.
2. **On your laptop**, choose *Send links*, pick the other computer and type the code.
3. **On your laptop**, press *Make default*. Windows may open its settings so that you can choose Link Relay there.
4. **On both**, turn on *Start when you log in*.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/pairing-dark.png">
  <img src="docs/images/pairing-light.png" alt="Pairing. The other computer shows a 6-digit code and its IP address, and the code is typed on the laptop.">
</picture>

Now click a magnet link. Most browsers download a .torrent file first, so open the downloaded file, or set your browser to always open that type.

## Questions

**The laptop can't find the other computer.**
Check that both are on the same network, that Link Relay is open on both, and that the other computer's firewall allows it. You can also choose *Enter an IP address instead* and type the address shown under the code.

**Can torrents be added without a prompt?**
Yes. Turn the prompt off in your torrent app's options. For qBittorrent on Windows or Linux, you can instead choose the qBittorrent program in Link Relay's settings and add the option `--skip-dialog=true`.

**Can I keep the .torrent files?**
Yes. Choose a folder under *Save .torrent files to* in the receiving computer's settings.

**Does it work over the internet?**
No, only on your home network. Links you click elsewhere wait until you're back.

**What happens when I remove a link from the list?**
It disappears from both lists. The torrent in your torrent app stays, and so does a .torrent file saved to your folder.

## More

- [Run it on a server, in Docker or on a NAS](docs/server.md)
- [How it works, and how to build it](docs/development.md)

Something wrong, or an idea? [Open an issue](../../issues). Link Relay is written with the help of AI and tested on real computers.

## License

[MIT](LICENSE)
