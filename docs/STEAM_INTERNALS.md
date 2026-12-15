# How Steam's Remote Play Together works, as far as this app depends on it

Notes from reading the Windows Steam client (build `1794536281`, the 64-bit packages from Valve's public update server). Only conclusions are recorded here; no Valve code or binaries are part of this repository. Addresses and offsets change with every build. The method names are what `rpt.rs` resolves at run time, so the names are what matters.

## Who does what

| Part | Where | Role |
|---|---|---|
| `IClientRemoteClientManager` | `steamclient64.dll` | Groups, invites, guest input, the desktop flag. `rpt.rs` calls it. |
| `CGameStreamManager` | `SteamUI.dll` (`src/steamUI/gamestream`) | The host side of the stream: picks what to capture, encodes, sends. |
| Game capture | `GameOverlayRenderer64.dll` inside the game | Hooks the game's swap chain and hands frames to Steam through shared memory `SteamGameStream_<game PID>_mem`. |
| Desktop capture | `SteamUI.dll` (`CDesktopCaptureDWM`, `CDesktopStreamWin32`, NvFBC) | DXGI desktop duplication, a DWM window surface, or BitBlt. |

## The desktop flag

`SetStreamingDesktopToRemotePlayTogetherEnabled(bool)` takes only a bool, with no group id. The Steam UI's JavaScript wraps it with a group id, but the id never reaches the client. It stores one value for the whole Steam client and tells `SteamUI` about any change. The value stays set until something clears it or Steam restarts.

So a session must always state the flag when it starts. A session that died with the flag on would otherwise make the next window-only session share the whole desktop. `rpt::desktop_flag_plan` handles this: the flag is set at every start and cleared at teardown only if the session turned it on.

With the flag off and the game window not captured (for example the game is minimized or has no hooked frames yet), guests see Steam's own placeholder image (`graphics/broadcast/desktop_placeholder_rpt.jpg`) instead of the desktop.

## How Steam finds the game to capture

- A group is created for a 32-bit AppID: `BCreateRemotePlayGroup(AppId_t)`. Internally Steam stores it as a 64-bit `CGameID`.
- A process becomes known to Steam when the overlay runs in it. Steam records the process's game id from `SteamGameId`.
- `GetRemotePlayTogetherGroupIDForOverlayPID(pid)` matches the game id of an overlay process against each group's game id. The stream manager then tracks that game's processes and their windows ("Adding process %u for gameID %llu", "Adding window ... for process %u and gameID %llu") and captures one of those windows.

For non-Steam games this means the overlay launcher (`overlay.rs`) is what makes window-only streaming possible. The launcher sets `SteamGameId=480` and loads the overlay, so the game registers as game 480. The session host creates the group for AppID 480, so the two match. The launcher itself also registers as 480, but it has no window and no swap chain, so it offers nothing to capture.

Without the overlay in the game, nothing registers under 480. The only picture Steam then has is the desktop, which is why desktop streaming stays the default.

## Shortcut game ids

The stream manager accepts 64-bit shortcut ids (`CGameID` type 2) as valid. The group API does not take one: `BCreateRemotePlayGroup` and `BCreateRemotePlayInviteAndSession` take a 32-bit AppID. A group can therefore not be created for a non-Steam shortcut's own id. The 480 route is the only one available.

## Calls `rpt.rs` makes, checked against this build

| Method | Arguments as the client serializes them |
|---|---|
| `BCreateRemotePlayGroup` | `u32` AppID → bool |
| `GetLocalRemotePlayTogetherGroupID` | `u32` AppID → `u32` |
| `GetAvailableRemotePlayTogetherGuestID` | none → `u32` |
| `BCreateRemotePlayInviteAndSession` | `const RemotePlayPlayer_t*` (36 bytes copied), `u32` AppID → bool |
| `CancelRemotePlayInviteAndSession` | `const RemotePlayPlayer_t*` |
| `SetPerUser{Keyboard,Mouse,Controller}InputEnabled` | `const RemotePlayPlayer_t*`, bool |
| `SetStreamingDesktopToRemotePlayTogetherEnabled` | bool |
| `SetRemotePlayTogetherBitrateOverride` | `u32` |
| `DisbandRemotePlayTogetherGroup`, `ShowRemotePlayTogetherUI` | `u32` |
| `SetRemotePlayTogetherQualityOverride` | `u32` (see below) |
| `GetRemotePlayTogetherGroupIDForOverlayPID` | `u32` PID → `u32` group id, 0 when none |
| `BIsStreamingEnabled`, `BIsStreamingDisabledBySystemPolicy` | none → bool |

Every name `rpt.rs` looks up exists in this build. Existing is not the same as callable: see `GetPerUserInputSettings` below.

## Checking that Steam picked up the game

`GetRemotePlayTogetherGroupIDForOverlayPID(pid)` looks the PID up among the processes the overlay has reported. It takes the process's game id and returns the id of a live Remote Play Together group for that game, or 0. The session host asks this for every process below the overlay launcher, launcher excluded (it carries the overlay under 480 too). A match means Steam can capture the game window. With no match after `window_bind_timeout_secs` from `config.json` (45 by default, 0 never), the host turns the desktop flag on so guests are not left looking at the placeholder.

## 32-bit games

The overlay hooks `CreateProcessW/A` in the process it is loaded into. A child of the same bitness gets the overlay injected directly. For a 32-bit child of a 64-bit process ("Using %d-bit injection helper") it runs `bin\x86launcher.exe` from the folder `GameOverlayRenderer64.dll` was loaded from. `overlay.rs` loads the DLL from the Steam root, so `<Steam>\bin\x86launcher.exe` is the helper used; the diagnostic report says whether it is there.

The overlay skips children whose command line contains any of these (case ignored): `virtualmidisynth.exe`, `awesomium_process.exe`, `gameguard.des`, `gamemon.des`, `vconsole2.exe`, `steamerrorreporter.exe`, `processcapturer.exe`, `coherentui_host.exe`, the SteamVR processes (`vrcompositor.exe`, `vrserver.exe`, `vrmonitor.exe`, `vrdashboard.exe`, `vrstartup.exe`), `steamwebhelper.exe`, `spoolsv.exe`, `devenv.exe`, `photoshop.exe`, `notepad.exe`, `cefsharp.browsersubprocess.exe`, `lpp_broker.exe`, `nvngx_update.exe`, `CCVideoPlayer.exe`, `UnityCrashHandler64.exe`. It also skips them when a debugger is attached. Do not test window-only streaming with Notepad: it never gets the overlay. The environment variable `SteamNoOverlayUIDrawing` turns off the overlay's UI process.

## Remote Play switched off

`BIsStreamingEnabled` reports Steam's **Enable Remote Play** setting and `BIsStreamingDisabledBySystemPolicy` a policy block. Both guard pairing with remote devices; creating a Remote Play Together group does not read them. So the session host only warns when either is set, and never changes the setting itself (`SetStreamingEnabled` would rewrite the user's Steam setting).

## Quality override

`SetRemotePlayTogetherQualityOverride(u32)` and `SetRemotePlayTogetherBitrateOverride(u32)` log and pass the value to `SteamUI` as an internal event; the client keeps no copy and has no getter. The Steam UI stores it as the host's quality override. A value other than Automatic hides the quality choice in the guest's overlay. The values are the UI's `EStreamQualityPreference`: Automatic `-1`, Fast `1`, Balanced `2`, Beautiful `3`. The host sets the configured one when the group is live and Automatic at teardown.

## Guest input permissions

`GetPerUserInputSettings(player, out)` writes three bytes: keyboard, mouse, controller, in that order, the same fields the three `SetPerUser...InputEnabled` calls write. For the host itself it reports all three as on, and a flag on the player's group entry forces keyboard and mouse to on in the answer. It returns false when the player is not in a group.

It cannot be called from another process. Over the IPC pipe the session host uses, the client asserts `Cannot call IClientRemoteClientManager::GetPerUserInputSettings in cross-process pipe!`, and the next call on that pipe never returns: the host stops answering, `STOP` included, and the bitrate it changed is only put back by the next session. Checked live on Windows with client `1794536281`. `rpt::ipc_callable` keeps the host from calling it, so input permissions are written without reading them first, every heartbeat.

## Streaming log

`SteamUI` writes the stream's log to `<Steam>\logs\streaming_log.txt` and keeps the one before as `streaming_log.previous.txt`. Steam can also save per-session traces (`StreamVideoTrace.txt`, `StreamAudioTrace.txt`, a screenshot) under `<Steam>\streaming\`; the report does not read them. The diagnostic report carries the end of `streaming_log.txt` with IPv4 addresses and SteamIDs masked.

## Client version

The bootstrapper keeps the installed manifest at `package/steam_client_<platform>.manifest` (format `%s/%s/%s.manifest`). The file starts with the platform key (`"win64"`) and then `"version" "<unix timestamp>"`. `diagnostics::steam_client_version` reads the first `"version"` line, so it handles the file as is.
