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
- The stream manager tracks the processes the overlay reported under the group's game id, and their windows ("Adding process %u for gameID %llu", "Adding window ... for process %u and gameID %llu" in `logs\streaming_log.txt`), and captures one of those windows.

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
| `BIsStreamingEnabled`, `BIsStreamingDisabledBySystemPolicy` | none → bool |

Every name `rpt.rs` looks up exists in this build. Existing is not the same as callable: see `GetPerUserInputSettings` below.

## Checking that Steam picked up the game

`GetRemotePlayTogetherGroupIDForOverlayPID(pid)` does not tell. Checked live on client `1794536281`: Steam logged `Adding window 853580 (1) for process 5804 and gameID 480` for a game started by the overlay launcher, and the call still returned 0 for the game's PID and for its `gameoverlayui64.exe` (`-pid 5804 -gameid 480`). An earlier version of the host relied on it, so every window-only session fell back to the desktop after the timeout although Steam was capturing the game.

The session host reads Steam's `logs\streaming_log.txt` from where it ended at session start and looks for an `Adding window ... for process <pid> and gameID <appid>` line whose PID is below the overlay launcher (`rpt::captured_window_process`). Such a line means Steam captures that window for guests. With none after `window_bind_timeout_secs` from `config.json` (45 by default, 0 never), the host turns the desktop flag on so guests are not left looking at the placeholder. Steam starts a new log when it restarts; a file shorter than at session start is read from the beginning.

Chromium-based programs (Electron apps) render in a separate GPU process and present through DirectComposition. The overlay then never gets a frame in the window's process, and Steam never starts `gameoverlayui64.exe` for it. Checked on Grimoire (Electron): without switches there was no overlay; with `--in-process-gpu --disable-direct-composition`, Steam logged `GameOverlay: started 'gameoverlayui64.exe' ... for game process <main pid>`. The overlay launcher adds both switches when `LICENSE.electron.txt` or `chrome_100_percent.pak` sits next to the exe (`overlay::with_overlay_switches`).

The overlay draws only when the program presents a frame, and while open it takes the mouse and keyboard. A program that redraws only when something changes (egui, most desktop apps; seen with ArtCraft, egui on winit) left the open overlay at ~3 FPS and swallowing every click; `gameoverlay_ui.txt` logged `Warning: The game hasn't rendered a frame from us in over 10 seconds`. The overlay exports `BOverlayNeedsPresent`, but it answers only inside the program's process. The overlay launcher instead sends `RedrawWindow(RDW_INVALIDATE)` about every 16 ms to the visible, non-minimized top-level windows of the processes under it (`overlay::frame_pump`). Measured on an on-demand renderer (this app's own window): 0 ms CPU idle in 4 s, 47 ms in 4 s with the pump. Games that render on their own ignore the extra `WM_PAINT`.

## Inviting a friend

The Steam UI invites a friend with `SteamClient.RemotePlay.CreateInviteAndSession(group, steamid64, false)`: the account alone, guest id 0. A guest id belongs to a link slot (steam id 0). With both set, Steam answered `k_ERemoteClientLaunchTimeout` at once and nothing reached the friend, while `BCreateRemotePlayInviteAndSession` still returned true.

The answer comes as callback 1100028, `RemotePlayInviteResult_t`: `RemotePlayPlayer_t` (steam id @0, guest id @8, group @12; 36 bytes), `ERemoteClientLaunchResult` @36, game id (u64) @40, join URL @48 (link slots only). Results as the Steam UI names them: OK 1, Fail 2, RequiresUI 3, RequiresLaunchOption 4, RequiresEULA 5, Timeout 6, StreamTimeout 7, StreamClientFail 8, OtherGameRunning 9. The host reports a friend as invited only on OK; otherwise it says why and cancels the slot. On OK the Steam UI opens a chat with the friend, where the invite shows.

A friend invited by account streams as `{steam, guest 0, group}`: callback 1100042 (stream active) starts with that `RemotePlayPlayer_t`, and so does 1100030. The guest scan over other callbacks accepts only guest ids 1..64, because the invite-created callback 1100011 carries the same `{steam, 0, group}` before the friend joins. The host therefore takes the streaming guest from 1100042 itself (`rpt::streaming_guest`), lists them as a player and writes input permissions to `{steam, 0, group}`. Before, such a guest was never found: no player in the window and no keyboard or mouse for them.

The friend's chat draws the invite with a **Connect** button only while the inviter plays the invite's game: `inviter.persona.m_unGamePlayedAppID == invite.appID`, else the "invited you to play ... via Steam Remote Play" line as plain text. A game started through the overlay launcher does not count: Steam tracks its processes for capture ("Adding process ... for gameID 480" in `streaming_log.txt`) but never marks app 480 as running. A process whose Steam pipe is opened with `SteamAppId` set does count: Steam logs `Game process added : AppID 480` (`console_log.txt`) and `AppID 480 state changed : Fully Installed,App Running` (`content_log.txt`). It cannot be the session host itself: with `SteamAppId` set on the host, `BCreateRemotePlayInviteAndSession` still returned true and callback 1100011 still came, but the invite result 1100028 never did, so no link. The host instead starts `--app-presence` (`src/presence.rs`) with `SteamAppId` and `SteamGameId` set to the session's app id. The helper opens a pipe, connects the user and waits for its stdin to close, which happens when the host ends or dies.

## Moving controllers between players

Steam's Remote Play Together window calls `SteamClient.RemotePlay.MoveControllerToSlot(group, from, to)`. In `steamui.dll` that handler does not go to `IClientRemoteClientManager`: it takes `IClientController` (`IClientEngine` index 66, `GetIClientController(pipe)`), reads `GetGamepadIndexChangeCounter()` and calls `BSwapGamepadIndex(counter, from, to)`, then `OnRemotePlayUIMovedController()` on the Remote Play manager. Both controller calls work over the IPC pipe from the session host (checked on client 1794536281: two swaps returned true, the counter went up by one each). The host resolves them by name from the controller vtable the same way as the manager; when they are missing, the pad row's clicks do nothing and the log says so.

Steam reports slots with callback 1100030: `RemotePlayPlayer_t` (steam @0, guest id @8, group @12), the 0-based gamepad slot as u32 @36, 40 bytes. The host forwards each change as `PAD <slot> <steam> <guest>`; `PAD <slot> 0 0` is a slot left free. The window sends `SWAP_PAD <a> <b>`.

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
