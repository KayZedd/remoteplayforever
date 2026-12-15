# Changelog

All notable changes to this project are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.0] - 2026-12-15

### Added
- Pads row in the session dock: shows who holds gamepad slots 1-4 and swaps two slots on two clicks, the way dragging a controller works in Steam's Remote Play Together window. Shown while guests may use controllers.
- New window built on GPUI: a sidebar (Library, Guide, Settings), a game library with search and filters that lists installed Steam games and recently launched games, a launch panel and a session dock. Light and dark palettes follow the Windows setting.
- Experimental: share only a non-Steam game's window instead of the whole desktop (Settings switch, or `--window-stream` for one run). Steam then has to capture the game through the overlay loaded into it; off by default until confirmed. The "?" next to the switch explains how it works and where it stops (guests see the game as Spacewar, the game must draw through DirectX, OpenGL or Vulkan).
- Invite Steam friends straight from the window during a session. The list comes from the Steam client (`ISteamFriends`), sorted by who is in game (with the game's name when it is installed here), online, away or offline; names cached in `localconfig.vdf` stand in until the session starts.
- Per-game guest settings: keyboard, mouse, controller and host bitrate in the game's panel, each with a **Default** that follows Settings.
- Covers for any game: a picture picked in the game's panel, custom artwork set in Steam (non-Steam shortcuts found through `shortcuts.vdf`), Steam's library cache, else the executable's icon on the generated cover and in the list view.
- Pin games to the top of the library and sort it by recent, name or play time (Steam's `Playtime` from `localconfig.vdf`); the game panel shows the time played.
- Argument profiles per game: save the current arguments with **+**, pick a saved line before Play; Enter in the arguments field launches.
- Refresh button in the library: reads installed Steam games, covers, play time and friends again without a restart.
- Keyboard and gamepad navigation of the library: arrows / D-pad / left stick, Enter or A to launch, Esc or B to go back, Ctrl+F for search, F5 to refresh. XInput pads are read only while the window is in front, no session runs and no text field has focus.
- Tray icon during a session: hide the window to the notification area (by hand or when a game starts) and bring it back with a click; global hotkey Ctrl+Alt+I copies a link for one more guest, even from inside the game.
- **Copy diagnostic report** in Settings > Data: versions, Steam state, whether Steam's 32-bit overlay helper (`bin\x86launcher.exe`) is installed, the last vtable scan, the end of Steam's `logs\streaming_log.txt` and the end of `launch.log` for a bug report, with the profile folder, SteamIDs, IP addresses and links masked; the friend list never goes to the log.
- **Picture quality for guests** in Settings > Streaming: Guest picks (default), Fast, Balanced or Beautiful, set through Steam's host quality override for the session and reset to Guest picks at the end.
- A window-only session checks that Steam captures the game window. If Steam has not picked up the game window within 45 seconds (switch **Share the desktop if Steam misses the game window** under the window-only switch; the wait is `window_bind_timeout_secs` in `config.json`), guests get the desktop instead of a placeholder, and the session dock says so.
- A warning in the session dock and console when Remote Play is turned off in Steam's settings or by system policy.
- Session history: the game panel lists recent sessions (when, how long, who joined) and **Play again with ...** relaunches and invites the same friends once the session is live. Session time counts as play time for non-Steam games; Settings > Data can clear the history.
- Application icon (window, taskbar, installer) and Windows version information embedded in the exe.
- Drag a game's `.exe` onto the window to select it; Enter in the path field launches.
- "New version available" banner from a single anonymous GitHub releases lookup on start; switch in Settings.
- Header shows when Steam is not running, with a "Start Steam" button; the status refreshes every 2 seconds.
- Tooltips for the guest input switches, Copy and End session; recent games can be removed one by one and show when they were last played; Steam games list is sorted and counts results.
- First start follows the Windows display language.
- `scripts/bump_version.py` (version in Cargo.toml, Cargo.lock, installer.iss and CHANGELOG in one step), `SECURITY.md`, `CONTRIBUTING.md`.
- CI: `cargo deny` audit and release-script tests. Release workflow signs the installer and the portable exe with SignPath when `SIGNPATH_ORGANIZATION_ID` is configured.

### Changed
- The window toolkit moved from egui to GPUI (gpui-kit); the build needs Rust 1.100, pinned in `rust-toolchain.toml`.
- New application icon (exe, taskbar, tray, installer): the infinity-with-play mark on a dark tile, with a heavier version for 32 px and below. The sidebar logo is the same mark. `scripts/make_icon.py` builds `assets/icon.svg`, `assets/icon.ico` and `assets/forever.svg`.
- Release builds use thin LTO, one codegen unit and stripped symbols (smaller exe).
- `launch.log` rotates at 1 MB (previous log kept as `launch.log.old`).
- A guest appearing twice in the session card is listed once.
- Dependencies updated for RUSTSEC-2026-0592 (`url` 2.5.9).
- The installer-free release asset is now named `remoteplayforever-X.Y.Z-portable.exe` (was `-x64.exe`) and is described in the release notes and README.

### Fixed
- Inviting a friend from the list: the invite goes out by account alone (guest id 0), as Steam's own UI sends it. Before, it carried a guest slot as well, Steam answered with a launch timeout and nothing reached the friend, while the window said "Invite sent". The window now waits for Steam's answer: the friend shows as invited only when Steam confirms, otherwise the session dock says why (friend offline, in another game, no answer) and the slot is cancelled.
- A friend invite arrives with a **Connect** button instead of plain text. Steam's chat offers Connect only while the host plays the invite's game, and a game started through the overlay launcher does not count; a small helper (`--app-presence`) now keeps the session's app running in Steam for the whole session.
- A friend who joins through an invite from the list gets the keyboard and mouse (and shows as a player). The host looked for guests with a guest number only, and a friend invited by account has none, so they could watch but not move or click.
- Window-only sessions work with Electron and other Chromium-based programs: the overlay launcher starts them with `--in-process-gpu --disable-direct-composition`. Before, Chromium drew through its own GPU process, the overlay never got a frame, Shift+Tab did nothing and guests got no picture of the window.
- In window-only sessions the Steam overlay no longer freezes programs that redraw only on change (egui apps, most desktop apps): the overlay launcher asks their windows to repaint about 60 times a second. Before, Shift+Tab opened the overlay at ~3 FPS and nothing could be clicked.
- Window-only sessions no longer fall back to the desktop while Steam is capturing the game. The check asked `GetRemotePlayTogetherGroupIDForOverlayPID`, which returns 0 even then; it now reads Steam's `logs\streaming_log.txt` for the game window Steam captures.
- `launch.log` no longer repeats "compat: Game matches keyboard-only known title" on every frame; the controller guess is made once per game.
- The session host no longer calls `GetPerUserInputSettings`. Steam refuses it from another process, and the call left the host hung on the next guest input change: **End session** did nothing and Steam's bitrate stayed at the session's value. Input permissions are written on every heartbeat, as before.
- **Add game** and dropping an `.exe` on the window put the game in the library (not played yet) and select it; before, the game only showed up after its first launch. The list of non-Steam games is no longer cut at 15, which dropped the oldest from the library, and **Clear recent games** forgets launch times instead of removing the games.
- **Add game**, **Browse...** and **Change cover** no longer crash the app on Windows. The file picker opens without blocking the window, and a second click while it is open does nothing.
- `cargo test` no longer writes made-up games and bitrates into the user's `launch.log`, whose end goes into diagnostic reports.
- A window-only session could still share the whole desktop when an earlier session ended without turning desktop sharing back off: Steam keeps that switch for the whole client, so every session now sets it at start.
- A game launched again under a path with different letter case (`C:\Games\a.exe` vs `c:\games\A.EXE`) replaces its recent entry instead of adding a second one, and removing it from the list removes every case variant.

## [0.1.1] - 2026-11-02

### Added
- GitHub Actions: CI (fmt, clippy, tests, release build) on every push and PR; release workflow that builds the installer on a `vX.Y.Z` tag and publishes it with SHA-256 checksums and build provenance attestations.
- README with screenshots, FAQ and a "Works with" table; Polish README (`README.pl.md`).
- Game compatibility list (`docs/COMPATIBILITY.md`) and issue templates for bug and compatibility reports.

### Changed
- Code formatted with `rustfmt` and cleaned up for `clippy -D warnings`. No behaviour change.

## [0.1.0] - 2026-10-13

### Added
- First release: Remote Play Together sessions for Steam and non-Steam games, Steam overlay launcher for non-Steam games, guest links, live guest keyboard / mouse / controller switches, English and Polish interface, Inno Setup installer.

[Unreleased]: https://github.com/KayZedd/remoteplayforever/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/KayZedd/remoteplayforever/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/KayZedd/remoteplayforever/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/KayZedd/remoteplayforever/releases/tag/v0.1.0
