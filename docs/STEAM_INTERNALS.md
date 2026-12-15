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

Every name `rpt.rs` looks up exists in this build.

## Client version

The bootstrapper keeps the installed manifest at `package/steam_client_<platform>.manifest` (format `%s/%s/%s.manifest`). The file starts with the platform key (`"win64"`) and then `"version" "<unix timestamp>"`. `diagnostics::steam_client_version` reads the first `"version"` line, so it handles the file as is.
