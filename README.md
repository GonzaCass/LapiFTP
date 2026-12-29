**English** | [Español](README.es.md)

# LapiFTP

FTP, FTPS and SFTP file manager for Windows, made for people who connect to many devices: consoles, PCs, NAS boxes, Raspberry Pis, servers and phones. Works on Windows 10 and 11.

![LapiFTP](docs/screenshot.png)

## Features

- **Saved devices with their own icon**: 31 drawings (PlayStation, Xbox, Nintendo, Steam Deck, PC, NAS, router and more), a custom colour or your own picture. Sort them into groups and favourites, and see which ones are on in your network.
- **Favourite folders**: star them on the device or on your PC. Your devices' folders also show up on the home screen and open in one click.
- **See what takes up space**: the size of every file and every folder, plus the free disk space on each side. SFTP shows free and total; over FTP it depends on the server reporting it.
- **Saved by name**: if you add a device by IP, LapiFTP looks up its network name and keeps finding it even if the IP changes.
- **Presets for each device**: picking a console fills in the usual protocol, port and number of simultaneous transfers.
- **All your devices on one screen**: your PC, your console and your handheld side by side. Click a device to add it and drag files from any of them to any other, into a folder too, or from Windows Explorer. While you drag, you see where the files will be copied.
- **From one device to another**: for example from a console to your NAS. Data goes through your PC's memory without using its disk. Opening a second folder of the same device also lets you copy between its drives, such as from USB to internal storage.
- **Move without transferring again**: within the same device, drag to another folder or use Ctrl+X and Ctrl+V.
- **See differences** between two folders: what is missing, newer or a different size.
- **Back and forward with the mouse**: the side buttons act on the pane under the pointer.
- **Find what you copied**: right-click a transfer to see the file on each device, open its folder in Explorer, copy its path or retry. You can keep browsing while files are transferring.
- **Transfer queue** that you can pause, close and continue another day from where each file stopped. It retries dropped connections, limits speed and asks before replacing files.
- **Direct editing**: open a file from the device and it is uploaded every time you save it.
- **Imports your FileZilla connections**.
- **Automatic updates**: checks GitHub Releases and installs the new version in one click.

![Several devices on one screen](docs/device.png)

![Right-clicking a transfer](docs/relay.png)

![Add a device](docs/add.png)

## Good to know

- The interface is in Spanish.
- Plain FTP encrypts nothing, and it is what most consoles use. Use it only inside your own network.
- Passwords are stored encrypted with your Windows account (DPAPI).
- The first time you connect to an encrypted device you see its fingerprint, and LapiFTP warns you if it changes later.
- Not every device reports a network name, consoles in particular. Those are saved by IP: reserve it in your router so it does not change.
- Some servers can't continue an interrupted file. In that case it starts over.
- Transfers from quick connections you did not save are not kept when you close.

## Download

Download `LapiFTP-Setup-0.7.0.exe` from [Releases](https://github.com/GonzaCass/LapiFTP/releases/latest). It installs for your user in `%LOCALAPPDATA%\Programs\LapiFTP` without admin rights. A portable `LapiFTP-0.7.0-portable-windows-x64.exe` is also available.

**Requirements**: Windows 10 or 11 (x64) with WebView2, which ships with Windows 11 and Edge.

## Build from source

You need Rust (`x86_64-pc-windows-msvc`), Node and [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
./build.ps1
```

The portable executable and the installer are written to `dist/`. The interface is built with React and Tailwind from `web/`; its output is committed, so `cargo build --release` works without Node. `npm run dev` inside `web/` opens it in the browser with made-up data.

`cargo test` runs the unit tests. `tests/servers.py` starts local FTP, FTPS and SFTP servers (it needs `pyftpdlib`, `pyopenssl` and `paramiko`) and `tests/probar.sh` runs the live tests against them.

## License

[MIT](LICENSE)
