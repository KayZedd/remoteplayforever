<div align="center">

# RemotePlayForever

**Steam Remote Play Together for any game.**<br>
Emulators, GOG, Epic, non-Steam games and Steam games that never enabled it.

[![Release](https://img.shields.io/github/v/release/KayZedd/remoteplayforever?color=blue)](https://github.com/KayZedd/remoteplayforever/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/KayZedd/remoteplayforever/total?color=brightgreen)](https://github.com/KayZedd/remoteplayforever/releases)
[![CI](https://github.com/KayZedd/remoteplayforever/actions/workflows/ci.yml/badge.svg)](https://github.com/KayZedd/remoteplayforever/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%20x64-lightgrey.svg)](#limitations)

### [⬇ Download the installer](https://github.com/KayZedd/remoteplayforever/releases/latest)

English | [Polski](README.pl.md)

<img src="docs/img/launch.png" alt="RemotePlayForever: Launch tab with a Steam game selected" width="720">

</div>

Pick a game, press launch, send the link. Your friend joins from Steam or the free **Steam Link** app (PC, Mac, Linux, Android, iOS, TV) and needs neither the game nor a fast computer.

- **No donor game.** Nothing to own, nothing to configure in Steam.
- **Nothing is changed in the game's folder.**
- **Guest controllers work** in non-Steam games too, through Steam's own overlay and Steam Input.
- **Built to survive Steam updates.** Steam's internal methods are found by name at runtime, not by hardcoded offsets.
- **One click per extra guest.** Live switches for each guest's keyboard, mouse and controller.
- English and Polish interface.

## Works with

| Source | For example | Guests see |
|---|---|---|
| Emulators | Ryujinx, Yuzu forks, RetroArch, PCSX2, Dolphin, Cemu | Your desktop |
| GOG, Epic, itch.io, standalone `.exe` | anything you can start from an `.exe` | Your desktop |
| Steam games without Remote Play Together | any installed Steam game | The game window |
| Steam games with Remote Play Together | works too, with the extra guest and input controls | The game window |

Anything that starts from an `.exe` can be launched. Titles people actually played are in the [compatibility list](docs/COMPATIBILITY.md). Played something? [Report it](https://github.com/KayZedd/remoteplayforever/issues/new?template=game_report.yml).

## Quick start

1. Start **Steam** and sign in.
2. [Install](https://github.com/KayZedd/remoteplayforever/releases/latest) and run **RemotePlayForever**. Prefer no install? Grab `remoteplayforever-X.Y.Z-portable.exe` from the same page and run it from anywhere (no Start menu shortcut or right-click entry).
3. In the **Library** pick a game or add any `.exe` with **Add game**, then press **Start shared session** (or double-click the cover). The refresh button next to **Add game** reads Steam again after you install something, without restarting the app. No mouse needed: arrow keys or a gamepad's D-pad and left stick move through the games, Enter or A launches, Esc or B goes back, Ctrl+F jumps to search, F5 refreshes. The pad is only read while the window is in front and no session runs (guests' controllers reach the host as pads too). Open **Game details and arguments** to see the executable and create a desktop shortcut. Arguments you use often can be saved with **+** next to the field and picked again from the chips under it. The library is a grid of covers with search, filters, a list view and three orders (recent, A-Z, most played by Steam's play time); the star pins favorites to the top. A cover is the picture you pick with the palette icon, else the custom artwork set in Steam (also for non-Steam games added to Steam), else Steam's library cache; a game without artwork gets a monochrome cover with its initials and icon when available.
4. Invite friends: pick them in **Invite Steam friends** next to the game, sorted by who is in game, online, away or offline (the invite lands in their Steam chat), open Steam's own invite window, or send the **guest link**, which is on your clipboard a few seconds after launch.
5. Close the game or press **End session** to disconnect the guests.

The session dock at the bottom of the window shows the link, an **Another guest** button (one link is for one person) and live switches for the guests' keyboard, mouse and controller. While a session runs the app has a tray icon: the dock's minimize button (or **Hide the window to the tray when a game starts** in Settings) tucks the window away, a click on the icon brings it back, and **Ctrl+Alt+I** from anywhere, even inside the game, copies a link for one more guest and confirms with a notification. Finished sessions are remembered per game (when, how long, who joined); the game panel lists the last three and, when the last guests are Steam friends, **Play again with ...** launches the game and invites them as soon as the session is live. Time in sessions also counts as play time for games outside Steam.

You can also drag the game's `.exe` onto the window, or press Enter in the path field.

The launcher uses a dark theme. A white switch with the thumb on the right means on. A gray switch with the thumb on the left means off. The sidebar filters the library. Check the sharing notice before launch, especially when desktop fallback is enabled. To reduce motion, disable animation effects in Windows accessibility settings and restart the app. In `--demo`, sample invite links stay out of the clipboard unless you copy them.

Language (follows Windows on first start), default guest permissions, clipboard behaviour and the update check are on the **Settings** page. The update check is one anonymous request to github.com on start and can be switched off.

Under **Settings > Streaming**, set the host bitrate per guest. The default **0** keeps Steam's current setting. RPF applies a positive limit before invites and restores the previous saved Steam value at session end. If the helper is interrupted, RPF retries restoration the next time you host. **Picture quality for guests** (Guest picks / Fast / Balanced / Beautiful) fixes Steam's quality preset for everyone during the session; anything but **Guest picks** locks the choice in the guests' overlay. Each guest sets their codec preference on their own device under **Steam > Settings > Remote Play > Advanced Client Options**.

<details>
<summary><b>More screenshots</b></summary>
<br>

| Steam games | Built-in guide | Settings |
|---|---|---|
| <img src="docs/img/steam-games.png" alt="Steam games tab" width="280"> | <img src="docs/img/guide.png" alt="Guide tab" width="280"> | <img src="docs/img/settings.png" alt="Settings tab" width="280"> |

</details>

## FAQ

**Does my friend need the game?** No. They need a Steam account or the free Steam Link app. The game runs on your PC and is streamed to them.

**Is it safe? Will I get banned?** The app does not read or write game memory and does not touch the game's files. For non-Steam games it loads Steam's own `GameOverlayRenderer64.dll`, the same overlay Steam puts into every game it starts. Games with kernel anti-cheat (EAC, BattlEye, Vanguard) may still object to an unusual launch, so do not use it with competitive online games. No guarantees: it relies on undocumented Steam internals.

**Why does my antivirus complain?** The app attaches to Steam and loads the overlay module into another process, which some heuristic engines flag. Releases after 0.1.0 are built by [GitHub Actions](.github/workflows/release.yml) from the tagged commit and carries a build provenance attestation and SHA-256 checksums, see [Verifying a download](#verifying-a-download).

**Windows says "Windows protected your PC" (SmartScreen).** Releases are not code-signed yet, so a fresh download is unknown to SmartScreen. Verify the file ([Verifying a download](#verifying-a-download)), then **More info**, **Run anyway**. See [SECURITY.md](SECURITY.md).

**The guest's controller does nothing in a non-Steam game.** See [Controller ignored by a non-Steam game?](#controller-ignored-by-a-non-steam-game) below. One-time setup in Shift+Tab.

**Steam Deck / Linux / macOS host?** No. The host must be Windows x64. Guests can use any platform.

**Something broke after a Steam update.** [Open an issue](https://github.com/KayZedd/remoteplayforever/issues/new?template=bug_report.yml) and paste the text from **Settings > Data > Copy diagnostic report**: app, Windows and Steam client versions, the Remote Play methods the last session found, whether Steam's 32-bit overlay helper is installed, the end of Steam's `logs\streaming_log.txt` and the end of `%LOCALAPPDATA%\RemotePlayForever\launch.log`, with your profile folder, SteamIDs, IP addresses and invite links masked.

## How it works

The app attaches to the running, signed-in Steam client through `steamclient64.dll` and calls its internal `IClientRemoteClientManager`, the same interface the Steam overlay uses for "Invite to Remote Play Together":

1. `BCreateRemotePlayGroup(AppID)` creates a Remote Play Together group for the game.
2. `BCreateRemotePlayInviteAndSession` creates a guest slot. With no SteamID it returns an **invite link**; with a friend's SteamID Steam sends the invite to that friend directly. During a session the friend list, with who is online or in game, comes from the Steam client's public `ISteamFriends` interface; before that, and if that interface does not answer as expected, names cached in the signed-in account's `localconfig.vdf` are shown.
3. `SetPerUser{Keyboard,Mouse,Controller}InputEnabled` grants input to guests.
4. `DisbandRemotePlayTogetherGroup` disconnects the guests when the game exits.

Two launch modes, chosen automatically:

| Game | How it starts | Session AppID | Guests see |
|---|---|---|---|
| Installed Steam game | Steam launches it under **its own AppID** (license, DRM and overlay behave as usual) | The game's AppID | The game window |
| Non-Steam game | From its `.exe`, with the **Steam overlay** (Shift+Tab, Steam Input, guest controllers) | `480`, used only as a label; nothing is installed | **Your whole desktop** |

> With a non-Steam game guests see your whole desktop. Close private windows before sending the link.
>
> **Experimental:** Settings > **Share only the game window for non-Steam games** (or `--window-stream`) leaves the desktop out and lets Steam capture the game through the overlay loaded into it. Not confirmed to work yet: if guests see a black screen or no picture, turn it off. `launch.log` says whether the overlay loaded (`overlay: loaded ...`).

### The overlay in a non-Steam game

Steam only puts its overlay into games it launches itself, but the overlay library follows child processes on its own. A small windowless launcher (`remoteplayforever.exe --overlay-launch`, [src/overlay.rs](src/overlay.rs)) loads Steam's own `GameOverlayRenderer64.dll`, sets `SteamGameId` and `SteamOverlayGameId` to `480` and only then starts the game. Steam registers the game's process and window under that id, which is what makes Steam Input and guest controllers work.

### Surviving Steam updates

The interface is undocumented and the order of its methods shifts between client builds, so the app **never calls by index**. Every client method is an IPC stub that references its own name as a string; at startup the app builds a `name -> index` map from them (`scan_vtable_names` in [src/rpt.rs](src/rpt.rs)). If a method it needs is gone, the session reports an error instead of guessing.

The session runs in a separate helper process (`remoteplayforever.exe --host-session`), so a bad call into Steam's internals cannot take the window down.

## Guests

- They open the link in Steam or in the **Steam Link** app (Windows, macOS, Linux, Android, iOS, Android TV).
- They get the keyboard and mouse, and a controller when the game supports one (setting **Guest controller**: automatic / on / off). Each game can override keyboard, mouse, controller and bitrate under **Guests in this game** in its panel; **Default** follows Settings.
- The stream's frame limit is set by the guest: Steam -> Settings -> Remote Play -> advanced client options -> **Framerate limit** (up to 240 FPS). The host cannot raise it.

### Guest motion for emulators

Toggle **Motion** under **Guests may use** during a session, or enable **Forward guest motion (Cemuhook UDP)** in Settings as the default. Motion is forwarded while controller input is allowed. Set the emulator to the same local IPv4 address and port (default: 127.0.0.1:26760). Remote controllers use their Steam gamepad slots 0 through 3. Bind motion for each player in the emulator. Both the portable EXE and the installer use Steam Input from the host’s Steam installation.

### Controller ignored by a non-Steam game?

A non-Steam game is registered under id `480` (Spacewar), and Steam Input has its own layouts for that id: Spacewar's action set for Xbox controllers, an empty one for DualSense. Neither behaves like a plain gamepad, so the game sees no input. Once:

1. In the game press **Shift+Tab** and open **Controller settings**.
2. For **every** controller tab (yours and each guest's) choose a layout from the **Gamepad** template.

Steam remembers the choice per controller type. Guest controllers appear in that list only after the guest has joined.

## Command line

```bash
# Open the window and launch a game with a session right away
remoteplayforever.exe --run "C:\Games\MyGame\game.exe"

# Same in the console, no window (blocks until the game closes, prints the link)
remoteplayforever.exe --cli --run "C:\Games\MyGame\game.exe"

# Extra arguments for the game
remoteplayforever.exe --run "C:\Emulators\yuzu.exe" --args "-f" "-g" "C:\Roms\game.nsp"

# Console menu
remoteplayforever.exe --cli

# List installed Steam games
remoteplayforever.exe --list-games

# Try the window with made-up games and a simulated session (nothing is saved or started)
remoteplayforever.exe --demo

# Experimental, this run only: share a non-Steam game's window instead of the desktop
remoteplayforever.exe --window-stream --run "C:\Games\game.exe"
```

## Verifying a download

Releases after 0.1.0 are built by GitHub Actions and every `.exe` carries a build provenance attestation. Check it with the [GitHub CLI](https://cli.github.com/):

```bash
gh attestation verify RemotePlayForever-Setup-X.Y.Z.exe --repo KayZedd/remoteplayforever
```

Or compare the SHA-256 against `SHA256SUMS.txt` from the same release:

```powershell
Get-FileHash .\RemotePlayForever-Setup-X.Y.Z.exe -Algorithm SHA256
```

## Limitations

- Windows x64 with a running, signed-in Steam client.
- A non-Steam game is shared as the **whole desktop**, not a single window (an experimental window-only mode is in Settings).
- For a Steam game the app starts the game's default launch option. Picking another `.exe` from its folder (a mod loader, say) still starts the game through Steam.
- It relies on Steam internals. A large client update may need a new release. Each session is logged to `%LOCALAPPDATA%\RemotePlayForever\launch.log`.
- Antivirus false positives are possible, see the [FAQ](#faq).
- Not affiliated with Valve. Use at your own risk.

### For maintainers: when Valve changes a signature

Method names resolve on their own, but **arguments** can change (`BCreateRemotePlayGroup` and `GetLocalRemotePlayTogetherGroupID` started taking the AppID at some point). Every client method is an IPC stub that serializes its arguments in order, so a disassembly shows the size of each argument and of the return value. The real call order is also visible in Steam's own interface code, `Steam\steamui\*.js` (`SteamClient.RemotePlay.*`).

## Building

Rust 1.100 (pinned in `rust-toolchain.toml`, edition 2024):

```bash
git clone https://github.com/KayZedd/remoteplayforever.git
cd remoteplayforever
cargo test
cargo build --release
```

The binary is `target\release\remoteplayforever.exe`. For an installer (Inno Setup 6): `./build_installer.ps1`.

Layout:

| File | Role |
|---|---|
| [src/rpt.rs](src/rpt.rs) | Session host: Steam client attachment, group, invites, guest input |
| [src/overlay.rs](src/overlay.rs) | Launcher that starts a non-Steam game with the Steam overlay |
| [src/session.rs](src/session.rs) | Line protocol between the app and the session host |
| [src/runner.rs](src/runner.rs) | Launch plan and the game + session lifecycle |
| [src/update.rs](src/update.rs) | "New version" lookup against GitHub releases |
| [src/gui/](src/gui/), [src/ui.rs](src/ui.rs) | Window (library, guide, settings, session dock) and console interfaces |
| [src/i18n.rs](src/i18n.rs) | Interface language |

### CI and releases

- [`.github/workflows/ci.yml`](.github/workflows/ci.yml): every push to `master` and every PR runs `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test` and a release build on `windows-latest`. The `.exe` is attached to the run as an artifact.
- [`.github/workflows/release.yml`](.github/workflows/release.yml): pushing a tag `vX.Y.Z` builds the installer and publishes a GitHub release with the installer, the bare `.exe` and `SHA256SUMS.txt`, plus a build provenance attestation for each `.exe`. The tag must match `version` in `Cargo.toml` and `MyAppVersion` in `installer/installer.iss`, otherwise the job fails.

```bash
git tag vX.Y.Z && git push origin vX.Y.Z
```

## Credits

- [RemotePlayWhatever](https://github.com/m4dEngi/RemotePlayWhatever) by m4dEngi: the original technique.
- [RemotePlayForge](https://github.com/okabeeer/RemotePlayForge) by okabeeer (MIT): resolving methods by name and the group -> invite -> input sequence.

## Support the project

If it saved you buying a second copy of a game, a ⭐ helps other people find it. Bug reports and [compatibility reports](https://github.com/KayZedd/remoteplayforever/issues/new?template=game_report.yml) help even more.

## License

[MIT](LICENSE). "Steam" and "Remote Play Together" are trademarks of Valve Corporation.
