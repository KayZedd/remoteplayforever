//! Remote Play Together session host (runs in its own process: `--host-session <appid>`).
//!
//! Attaches to the running Steam client through `steamclient64.dll` and drives its internal
//! `IClientRemoteClientManager`: creates a Remote Play Together group for the given AppID, creates
//! guest invite links, keeps the group published and applies per-guest input permissions.
//! No donor game is involved: the session is bound to whatever AppID the caller passes.
//!
//! The interface is undocumented and its vtable layout shifts between Steam client builds, so
//! methods are never called by hardcoded index. Each client stub references its own name as a
//! string, which lets us build a name -> index map at runtime (`scan_vtable_names`).
//! Technique and call sequence follow RemotePlayForge (MIT, okabeeer) and RemotePlayWhatever.
//!
//! It is a separate process because the group only creates reliably from a fresh process whose
//! calling thread is not an STA (the GUI thread is), and so that a bad call into Steam's
//! internals can only take down this helper, never the GUI.

use crate::i18n::tr;
use crate::runner::log;
use crate::session::{GuestInputs, HostCommand, HostEvent, InputKind};
use crate::steam::{STEAM_ID_BASE, vfn};
use crate::steam_friends::{INDIVIDUAL_ACCOUNT_HIGH, SteamFriends};
use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const CB_REMOTE_PLAY_FIRST: i32 = 1_100_000;
const CB_REMOTE_PLAY_LAST: i32 = 1_100_100;
const CB_INVITE_RESULT: i32 = 1_100_028;
/// Fires repeatedly while a guest is actually streaming.
const CB_STREAM_ACTIVE: i32 = 1_100_042;
/// Fire on every group publish; too frequent to be worth logging.
const CB_GROUP_REFRESH: [i32; 2] = [1_100_035, 1_100_038];
/// Guest joined / session changed: the group has to be re-published to list the guest as a player.
const CB_MEMBERSHIP: [i32; 5] = [1_100_017, 1_100_026, 1_100_032, 1_100_033, 1_100_058];

/// `IClientEngine::GetIClientRemoteClientManager`. The engine object is not an IPC stub, so it
/// carries no name strings; the result is validated by name before any use (see `Host::attach`).
const ENGINE_GET_REMOTE_CLIENT_MANAGER: usize = 56;
/// `IClientEngine::GetIClientController(pipe)`: Steam Input. Steam's own window moves a Remote
/// Play controller with `GetGamepadIndexChangeCounter` + `BSwapGamepadIndex` here (steamui.dll's
/// `RemotePlay.MoveControllerToSlot` handler, client 1794536281). Validated by name like the
/// Remote Play manager.
const ENGINE_GET_CONTROLLER: usize = 66;
const CONTROLLER_METHODS: [&str; 2] = ["GetGamepadIndexChangeCounter", "BSwapGamepadIndex"];
/// A player's controller got a gamepad slot: `RemotePlayPlayer_t` and the 0-based slot at 36.
const CB_CONTROLLER_INDEX: i32 = 1_100_030;
/// Slot of a callback 1100030 payload.
const PAD_SLOT_OFFSET: usize = 36;
const REQUIRED_METHODS: [&str; 4] = [
    "BCreateRemotePlayGroup",
    "GetLocalRemotePlayTogetherGroupID",
    "GetAvailableRemotePlayTogetherGuestID",
    "BCreateRemotePlayInviteAndSession",
];

const MAX_CALLBACK_PAYLOAD: usize = 4096;
/// How often the friend list (and who is online or in game) is read again during a session.
const FRIENDS_REFRESH: Duration = Duration::from_secs(20);

#[repr(C)]
struct CallbackMsg {
    user: i32,
    id: i32,
    param: *const u8,
    size: i32,
}

/// `RemotePlayPlayer_t`. The client copies 36 bytes from the pointer; the struct is 40 so a
/// read never runs past it.
#[repr(C)]
#[derive(Default)]
struct RemotePlayPlayer {
    steam_id: u64,
    guest_id: u32,
    group_id: u32,
    reserved: [u64; 3],
}

const _: () = assert!(std::mem::size_of::<RemotePlayPlayer>() >= 36);

/// Steam's "stream the desktop to Remote Play Together" flag, as `(at start, at teardown)`.
/// The flag is one value for the whole Steam client, not per group, and it stays set until
/// someone clears it or Steam restarts. A session therefore always states it at start: without
/// that, a session that died with the flag on would make a later window-only session share the
/// whole desktop. Off is Steam's default, so teardown only has to undo an "on".
pub fn desktop_flag_plan(desktop_stream: bool) -> (bool, Option<bool>) {
    (desktop_stream, desktop_stream.then_some(false))
}

/// What to tell the host when Remote Play is off in Steam, from `BIsStreamingEnabled` (the
/// "Enable Remote Play" setting) and `BIsStreamingDisabledBySystemPolicy`. Steam's client does
/// not check either when it makes a Remote Play Together group, so the session still starts;
/// the stream to guests is what may not come.
pub fn remote_play_off_warning(enabled: bool, disabled_by_policy: bool) -> Option<&'static str> {
    if disabled_by_policy {
        Some(tr(
            "Remote Play is turned off by a system policy on this PC. Guests may not be able to join; ask whoever manages this PC.",
            "Remote Play jest wyłączony przez zasady systemu na tym komputerze. Goście mogą nie móc dołączyć; zapytaj osobę, która zarządza tym komputerem.",
        ))
    } else if !enabled {
        Some(tr(
            "Remote Play is turned off in Steam. If guests cannot join, turn on Steam > Settings > Remote Play > Enable Remote Play.",
            "Remote Play jest wyłączony w Steam. Jeśli goście nie mogą dołączyć, włącz Steam > Ustawienia > Remote Play > Włącz Remote Play.",
        ))
    } else {
        None
    }
}

/// `Config::window_bind_timeout_secs` as a wait: 0 means never fall back to the desktop.
pub fn window_bind_timeout(secs: u32) -> Option<Duration> {
    (secs != 0).then(|| Duration::from_secs(secs.into()))
}

/// Where a window-only session stands with Steam's game capture.
#[derive(Debug, PartialEq, Eq)]
pub enum WindowBind {
    /// Steam ties a process of the game to the group: guests get the game window.
    Bound,
    /// Not yet; ask again later.
    Waiting,
    /// Steam never picked the game up: share the desktop so guests see something.
    FallBack,
}

/// `timeout` is how long to wait for Steam before sharing the desktop; `None` waits for good.
pub fn window_bind(bound: bool, waited: Duration, timeout: Option<Duration>) -> WindowBind {
    if bound {
        WindowBind::Bound
    } else if timeout.is_some_and(|t| waited >= t) {
        WindowBind::FallBack
    } else {
        WindowBind::Waiting
    }
}

/// The first of `pids` whose window Steam's stream manager started capturing for `game_id`,
/// from lines of Steam's `logs\streaming_log.txt` such as
/// `Adding window 853580 (1) for process 5804 and gameID 480`.
///
/// `GetRemotePlayTogetherGroupIDForOverlayPID` cannot answer this: it returned 0 for the game
/// process (and for its overlay UI process) while Steam was capturing the game window.
pub fn captured_window_process(log: &str, pids: &[u32], game_id: u32) -> Option<u32> {
    let game = format!(" and gameID {game_id}");
    log.lines().find_map(|line| {
        let rest = line.split_once("] Adding window ")?.1;
        let (_, rest) = rest.split_once(" for process ")?;
        let (pid, tail) = rest.split_once(' ')?;
        let pid: u32 = pid.parse().ok()?;
        (format!(" {tail}").trim_end() == game && pids.contains(&pid)).then_some(pid)
    })
}

/// Processes started under `root`, at any depth, from `(pid, parent pid)` pairs. The root itself
/// is left out: it is the overlay launcher, which carries the overlay under the same game id
/// but has no window to capture.
pub fn descendants(processes: &[(u32, u32)], root: u32) -> Vec<u32> {
    let mut found = vec![root];
    let mut next = 0;
    while next < found.len() {
        let parent = found[next];
        for &(pid, ppid) in processes {
            if ppid == parent && pid != parent && !found.contains(&pid) {
                found.push(pid);
            }
        }
        next += 1;
    }
    found.remove(0);
    found
}

/// Every running process as `(pid, parent pid)`.
pub(crate) fn process_list() -> Vec<(u32, u32)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let mut list = Vec::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return list;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snapshot, &mut entry);
        while ok != 0 {
            list.push((entry.th32ProcessID, entry.th32ParentProcessID));
            ok = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
    }
    list
}

/// A window-only session waiting for Steam to capture the game launched under `launcher`.
struct WindowWatch {
    launcher: u32,
    since: Instant,
    timeout: Option<Duration>,
    /// Steam's `logs\streaming_log.txt`, and how much of it was there when the session started.
    stream_log: Option<(PathBuf, u64)>,
}

impl WindowWatch {
    fn new(launcher: u32, timeout: Option<Duration>) -> Self {
        let stream_log = crate::steam::SteamInstallation::detect()
            .ok()
            .map(|s| s.steam_path.join("logs").join("streaming_log.txt"))
            .map(|path| {
                let len = std::fs::metadata(&path).map_or(0, |m| m.len());
                (path, len)
            });
        Self {
            launcher,
            since: Instant::now(),
            timeout,
            stream_log,
        }
    }

    /// What Steam wrote to its stream log since the session started. Steam starts a new file
    /// when it restarts; then the whole new file counts.
    fn new_stream_log(&self) -> String {
        use std::io::{Read, Seek, SeekFrom};
        let Some((path, start)) = &self.stream_log else {
            return String::new();
        };
        let Ok(mut file) = std::fs::File::open(path) else {
            return String::new();
        };
        let len = file.metadata().map_or(0, |m| m.len());
        let from = if len < *start { 0 } else { *start };
        let mut bytes = Vec::new();
        let _ = file
            .seek(SeekFrom::Start(from))
            .and_then(|_| file.read_to_end(&mut bytes));
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    pub steam: u64,
    pub guest_id: u32,
}

// ---------------------------------------------------------------------------------------------
// Pure helpers (unit tested)
// ---------------------------------------------------------------------------------------------

fn read_u32(bytes: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(off..off.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn read_u64(bytes: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(off..off.checked_add(8)?)?.try_into().ok()?,
    ))
}

/// Name of the client stub starting at `fn_off` inside a loaded module image: the first
/// `lea reg, [rip+disp32]` whose target is an identifier-looking string inside the image.
pub fn stub_name(image: &[u8], fn_off: usize) -> Option<String> {
    for k in 0..260 {
        let at = fn_off + k;
        let Some(ins) = image.get(at..at + 7) else {
            break;
        };
        if !matches!(ins[0], 0x48 | 0x4C | 0x49 | 0x4D) || ins[1] != 0x8D || ins[2] & 0xC7 != 0x05 {
            continue;
        }
        let disp = i32::from_le_bytes([ins[3], ins[4], ins[5], ins[6]]) as i64;
        let target = at as i64 + 7 + disp;
        if target < 0 || target as usize >= image.len() {
            continue;
        }
        let tail = &image[target as usize..];
        let raw = &tail[..tail.len().min(96)];
        let raw = &raw[..raw.iter().position(|&c| c == 0).unwrap_or(raw.len())];
        if raw.iter().any(|&c| !(33..=126).contains(&c)) {
            continue;
        }
        let letters = raw.iter().filter(|c| c.is_ascii_alphabetic()).count();
        if raw.len() >= 6 && letters >= 4 {
            return Some(String::from_utf8_lossy(raw).into_owned());
        }
    }
    None
}

/// Map method name -> vtable index for the vtable at `vtable_off` in a module loaded at `base`.
pub fn scan_vtable_names(image: &[u8], base: usize, vtable_off: usize) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for i in 0..400 {
        let Some(func) = read_u64(image, vtable_off + i * 8) else {
            break;
        };
        let func = func as usize;
        if func < base || func >= base + image.len() {
            break;
        }
        if let Some(name) = stub_name(image, func - base) {
            map.entry(name).or_insert(i);
        }
    }
    map
}

fn looks_like_url(s: &str) -> bool {
    s.len() >= 8 && s.contains('.') && s.contains('/') && !s.contains(' ')
}

fn printable_cstr(bytes: &[u8], off: usize) -> Option<&str> {
    let tail = bytes.get(off..)?;
    let run = &tail[..tail.iter().position(|&c| c == 0).unwrap_or(tail.len())];
    if run.is_empty() || run.iter().any(|&c| !(32..=126).contains(&c)) {
        return None;
    }
    std::str::from_utf8(run).ok()
}

/// Log the first `bytes` of a callback as hex (not the join link that follows them).
fn log_head(id: i32, payload: &[u8], bytes: usize) {
    let hex: String = payload
        .iter()
        .take(bytes)
        .map(|b| format!("{b:02x}"))
        .collect();
    log(&format!(
        "rpt: callback {id} ({} bytes): {hex}",
        payload.len()
    ));
}

/// Guest id of a new invite slot. A link slot (`steam` 0) takes the next free guest id. A friend
/// is invited by account alone, guest id 0, as the Steam UI does
/// (`SteamClient.RemotePlay.CreateInviteAndSession(group, steamid)`); with a guest id as well,
/// Steam answered the invite with a launch timeout and nothing reached the friend.
pub fn invite_guest_id(steam: u64, available: u32) -> u32 {
    if steam == 0 { available.max(1) } else { 0 }
}

/// How long Steam gets to say whether a friend invite went out.
const INVITE_ANSWER: Duration = Duration::from_secs(20);

/// `RemotePlayInviteResult_t` (callback 1100028), as seen on client 1794536281:
/// `RemotePlayPlayer_t` (steam id @0, guest id @8, group @12; 36 bytes), the launch result @36,
/// the game id @40 and the join URL @48 (empty for an invite to a friend).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InviteResult {
    pub steam: u64,
    pub guest_id: u32,
    pub group: u32,
    /// `ERemoteClientLaunchResult`; 1 is OK.
    pub result: u32,
}

const INVITE_RESULT_OFFSET: usize = 36;
const INVITE_URL_OFFSET: usize = 48;
const LAUNCH_OK: u32 = 1;

pub fn parse_invite_result(payload: &[u8]) -> Option<InviteResult> {
    Some(InviteResult {
        steam: read_u64(payload, 0)?,
        guest_id: read_u32(payload, 8)?,
        group: read_u32(payload, 12)?,
        result: read_u32(payload, INVITE_RESULT_OFFSET)?,
    })
}

/// Why Steam could not invite a friend, from `ERemoteClientLaunchResult` (the names the
/// Steam UI uses for the same codes). `None` when the invite went out.
pub fn invite_failure(result: u32) -> Option<&'static str> {
    Some(match result {
        LAUNCH_OK => return None,
        3 => tr(
            "Steam needs its window open on your friend's side",
            "Steam znajomego musi mieć otwarte okno",
        ),
        6 | 7 => tr(
            "your friend's Steam did not answer in time (offline, or Steam not running)",
            "Steam znajomego nie odpowiedział na czas (offline albo Steam nie działa)",
        ),
        8 => tr(
            "your friend's Steam could not start the stream",
            "Steam znajomego nie mógł uruchomić strumienia",
        ),
        9 => tr(
            "your friend is running another game",
            "znajomy ma uruchomioną inną grę",
        ),
        _ => tr("Steam refused the invite", "Steam odrzucił zaproszenie"),
    })
}

/// Join URL out of a `RemotePlayInviteResult_t` payload (see [`InviteResult`]). If the struct
/// moves, fall back to the first URL-looking string in the payload.
pub fn extract_url(payload: &[u8]) -> Option<String> {
    if let Some(s) = printable_cstr(payload, INVITE_URL_OFFSET).filter(|s| looks_like_url(s)) {
        return Some(s.to_string());
    }
    (16..payload.len())
        .filter(|&off| off == 0 || payload[off - 1] == 0)
        .filter_map(|off| printable_cstr(payload, off))
        .find(|s| looks_like_url(s) && (s.contains("s.team/") || s.contains("://")))
        .map(str::to_string)
}

/// Steam sometimes returns the link without a scheme ("s.team/..."), which is not clickable.
pub fn normalize_url(url: &str) -> String {
    let u = url.trim();
    let lower = u.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("steam://")
    {
        u.to_string()
    } else if let Some(rest) = u.strip_prefix("//") {
        format!("https://{rest}")
    } else {
        format!("https://{u}")
    }
}

/// Find guests with a Steam account in a Remote Play callback payload. Such callbacks carry
/// `RemotePlayPlayer_t {steam_id@0, guest_id@8, group_id@12}`; an entry counts only when its group
/// is our live group. Link slots that nobody claimed yet have steam_id 0 and are skipped (they
/// are addressed by guest id instead). The host is never listed.
pub fn scan_guests(payload: &[u8], live_group: u32, host_steam: u64) -> Vec<Guest> {
    let mut found: Vec<Guest> = Vec::new();
    if live_group == 0 {
        return found;
    }
    let mut off = 0;
    while off + 16 <= payload.len() {
        let steam = read_u64(payload, off).unwrap_or(0);
        let guest_id = read_u32(payload, off + 8).unwrap_or(0);
        let group = read_u32(payload, off + 12).unwrap_or(0);
        off += 4;

        let account = steam >> 32 == INDIVIDUAL_ACCOUNT_HIGH && steam as u32 != 0;
        if !account || steam == host_steam || group != live_group || !(1..=64).contains(&guest_id) {
            continue;
        }
        if !found.iter().any(|g| g.steam == steam) {
            found.push(Guest { steam, guest_id });
        }
    }
    found
}

/// The guest a stream-active callback (1100042) is about: `RemotePlayPlayer_t` at offset 0.
/// Unlike [`scan_guests`], guest id 0 counts: a friend invited by account streams as
/// `{steam, guest 0, group}` (seen on client 1794536281), and is addressed that way for input
/// permissions. The scan cannot allow 0, because the invite-created callback carries the same
/// triple before the friend has joined.
pub fn streaming_guest(payload: &[u8], live_group: u32, host_steam: u64) -> Option<Guest> {
    let steam = read_u64(payload, 0)?;
    let guest_id = read_u32(payload, 8)?;
    let group = read_u32(payload, 12)?;
    let account = steam >> 32 == INDIVIDUAL_ACCOUNT_HIGH && steam as u32 != 0;
    (live_group != 0 && account && steam != host_steam && group == live_group)
        .then_some(Guest { steam, guest_id })
}

/// `(slot, steam, guest)` from a controller-index callback (1100030) for `live_group`: Steam put
/// that player's controller in gamepad slot `slot` (0-based).
pub fn parse_pad(payload: &[u8], live_group: u32) -> Option<(u32, u64, u32)> {
    let steam = read_u64(payload, 0)?;
    let guest = read_u32(payload, 8)?;
    let group = read_u32(payload, 12)?;
    let slot = read_u32(payload, PAD_SLOT_OFFSET)?;
    (live_group != 0 && group == live_group && slot < 16).then_some((slot, steam, guest))
}

/// The setter calls that give a player the input permissions in `want`. All three are written
/// every time: Steam has no getter this process can call (see [`IN_PROCESS_ONLY`]).
pub fn input_changes(want: GuestInputs) -> [(&'static str, bool); 3] {
    [
        ("SetPerUserKeyboardInputEnabled", want.keyboard),
        ("SetPerUserMouseInputEnabled", want.mouse),
        ("SetPerUserControllerInputEnabled", want.controller),
    ]
}

/// Methods the client implements but refuses over the IPC pipe this process talks through.
/// Steam asserts "Cannot call ... in cross-process pipe!" and the next call on the pipe never
/// returns, which hangs the session host until it is killed (seen on client 1794536281).
const IN_PROCESS_ONLY: [&str; 1] = ["GetPerUserInputSettings"];

/// Whether the session host may call this `IClientRemoteClientManager` method at all.
pub fn ipc_callable(name: &str) -> bool {
    !IN_PROCESS_ONLY.contains(&name)
}

/// Player identities `(steam id, guest id)` that input permissions are written to. A link slot
/// is addressed with steam id 0 until someone with a Steam account claims it; from then on only
/// by that account. Writing both identities makes Steam treat one guest as two players, and
/// their single controller shows up twice on the host.
pub fn input_targets(max_invited_guest: u32, guests: &[Guest]) -> Vec<(u64, u32)> {
    let unclaimed = (1..=max_invited_guest)
        .filter(|id| !guests.iter().any(|g| g.guest_id == *id))
        .map(|id| (0, id));
    unclaimed
        .chain(guests.iter().map(|g| (g.steam, g.guest_id)))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Steam client attachment
// ---------------------------------------------------------------------------------------------

type CreateInterfaceFn = unsafe extern "C" fn(*const c_char, *mut i32) -> *mut c_void;
type BGetCallbackFn = unsafe extern "C" fn(i32, *mut CallbackMsg) -> u8;
type FreeLastCallbackFn = unsafe extern "C" fn(i32);

struct Host {
    rcm: *mut c_void,
    names: HashMap<String, usize>,
    pipe: i32,
    bget: BGetCallbackFn,
    bfree: FreeLastCallbackFn,
    appid: u32,
    desktop_stream: bool,
    host_steam: u64,
    guests: Vec<Guest>,
    max_invited_guest: u32,
    want: GuestInputs,
    guest_connected: bool,
    overlay_refreshed: bool,
    bitrate_override: Option<BitrateOverride>,
    friends: Option<SteamFriends>,
    window_watch: Option<WindowWatch>,
    /// The friend list last sent to the window.
    sent_friends: Option<Vec<crate::session::FriendState>>,
    /// Friends invited whose invite Steam has not answered yet, with when they were invited.
    pending_invites: Vec<(u64, Instant)>,
    /// `IClientController` with `CONTROLLER_METHODS` resolved, or `None` when this Steam build
    /// does not have them (pads then cannot be moved from the window).
    controller: Option<(*mut c_void, HashMap<String, usize>)>,
    /// Who Steam says holds each gamepad slot, as last sent to the window.
    pads: HashMap<u32, (u64, u32)>,
}

type SetBitrateFn = unsafe extern "C" fn(*mut c_void, i32);

/// Restores on normal teardown, startup errors and unwinding, including parent-pipe EOF.
struct BitrateOverride {
    rcm: *mut c_void,
    set: SetBitrateFn,
    previous: i32,
    marker: PathBuf,
    _session_lock: std::fs::File,
}

impl Drop for BitrateOverride {
    fn drop(&mut self) {
        unsafe { (self.set)(self.rcm, self.previous) };
        if let Err(error) = std::fs::remove_file(&self.marker) {
            log(&format!(
                "rpt: could not clear bitrate recovery marker: {error}"
            ));
        }
        log(&format!(
            "rpt: restored Steam bitrate override to {} kbps",
            self.previous
        ));
    }
}

fn save_bitrate_marker(path: &Path, previous: i32) -> std::io::Result<()> {
    // The caller holds the account lock. Publish only a complete, synced value.
    let temp = path.with_extension("tmp");
    let mut file = std::fs::File::create(&temp)?;
    writeln!(file, "{previous}")?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temp, path)
}

fn recover_bitrate_marker(path: &Path, restore: impl FnOnce(i32)) -> anyhow::Result<Option<i32>> {
    let contents = match std::fs::read_to_string(path) {
        Ok(value) => value,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let previous = contents.trim().parse::<i32>()?;
    restore(previous);
    std::fs::remove_file(path)?;
    Ok(Some(previous))
}

/// Error for a Steam client build whose internals no longer match what this host expects.
fn unsupported(what: &str) -> String {
    format!(
        "{} ({what})",
        tr(
            "Unsupported Steam client version",
            "Nieobsługiwana wersja klienta Steam"
        )
    )
}

fn emit(ev: HostEvent) {
    let line = ev.to_line();
    log(&format!("rpt: {}", log_line(&ev, &line)));
    let mut out = std::io::stdout();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// What `launch.log` keeps of an event line. The friend list is left out: it names every
/// friend, is resent on each presence change and the log ends up in public bug reports.
fn log_line<'a>(ev: &HostEvent, line: &'a str) -> std::borrow::Cow<'a, str> {
    match ev {
        HostEvent::Friends(list) => format!("FRIENDS ({} friends, not logged)", list.len()).into(),
        _ => line.into(),
    }
}

fn status(msg: impl Into<String>) {
    emit(HostEvent::Status(msg.into()));
}

impl Host {
    fn attach(appid: u32, desktop_stream: bool, inputs: GuestInputs) -> Result<Self, String> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::LibraryLoader::{
            GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
        };

        let steam = crate::steam::SteamInstallation::detect().map_err(|e| e.to_string())?;
        let dll = steam.steam_path.join("steamclient64.dll");
        if !dll.exists() {
            return Err(format!(
                "{} {}",
                tr("Not found:", "Nie znaleziono"),
                dll.display()
            ));
        }
        // steamclient64.dll resolves its own dependencies (tier0_s64.dll, ...) relative to the Steam dir.
        let _ = std::env::set_current_dir(&steam.steam_path);
        let wide: Vec<u16> = dll
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            let module = LoadLibraryExW(
                wide.as_ptr(),
                std::ptr::null_mut(),
                LOAD_WITH_ALTERED_SEARCH_PATH,
            );
            if module.is_null() {
                return Err(tr(
                    "Could not load steamclient64.dll",
                    "Nie udało się załadować steamclient64.dll",
                )
                .into());
            }
            let export = |name: &[u8]| {
                GetProcAddress(module, name.as_ptr()).ok_or_else(|| {
                    format!(
                        "{} {}",
                        tr(
                            "steamclient64.dll does not export",
                            "steamclient64.dll nie eksportuje"
                        ),
                        String::from_utf8_lossy(&name[..name.len() - 1])
                    )
                })
            };
            let create_interface: CreateInterfaceFn =
                std::mem::transmute(export(b"CreateInterface\0")?);
            let bget: BGetCallbackFn = std::mem::transmute(export(b"Steam_BGetCallback\0")?);
            let bfree: FreeLastCallbackFn =
                std::mem::transmute(export(b"Steam_FreeLastCallback\0")?);

            let client = create_interface(c"SteamClient019".as_ptr(), std::ptr::null_mut());
            if client.is_null() {
                return Err(unsupported("SteamClient019"));
            }
            let create_pipe: unsafe extern "C" fn(*mut c_void) -> i32 =
                std::mem::transmute(vfn(client, 0));
            let connect_user: unsafe extern "C" fn(*mut c_void, i32) -> i32 =
                std::mem::transmute(vfn(client, 2));
            let pipe = create_pipe(client);
            if pipe == 0 {
                return Err(tr(
                    "Steam is not running. Start Steam and sign in.",
                    "Steam nie jest uruchomiony. Uruchom Steam i zaloguj się.",
                )
                .into());
            }
            let user = connect_user(client, pipe);
            if user == 0 {
                return Err(tr(
                    "Nobody is signed in to Steam. Sign in and try again.",
                    "Brak zalogowanego użytkownika Steam. Zaloguj się w Steam.",
                )
                .into());
            }

            let engine = create_interface(
                c"CLIENTENGINE_INTERFACE_VERSION005".as_ptr(),
                std::ptr::null_mut(),
            );
            if engine.is_null() {
                return Err(unsupported("CLIENTENGINE_INTERFACE_VERSION005"));
            }
            let get_rcm: unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void =
                std::mem::transmute(vfn(engine, ENGINE_GET_REMOTE_CLIENT_MANAGER));
            let rcm = get_rcm(engine, pipe);
            if rcm.is_null() {
                return Err(tr(
                    "Steam did not provide its Remote Play manager (are you signed in?)",
                    "Steam nie udostępnił menedżera Remote Play (czy jesteś zalogowany?)",
                )
                .into());
            }

            let base = module as usize;
            let image = module_image(base).ok_or_else(|| unsupported("PE header"))?;
            let vtable = *(rcm as *const usize);
            if vtable < base || vtable >= base + image.len() {
                return Err(unsupported("IClientEngine layout"));
            }
            let names = scan_vtable_names(image, base, vtable - base);
            log(&format!(
                "rpt: resolved {} IClientRemoteClientManager methods by name",
                names.len()
            ));
            let mut remote_play: Vec<_> = names
                .iter()
                .filter(|(n, _)| n.contains("RemotePlay"))
                .map(|(n, i)| format!("{i}:{n}"))
                .collect();
            remote_play.sort();
            log(&format!(
                "rpt: Remote Play methods in this Steam build: {}",
                remote_play.join(" ")
            ));
            if let Some(missing) = REQUIRED_METHODS.iter().find(|m| !names.contains_key(**m)) {
                return Err(unsupported(missing));
            }

            let controller = {
                let get: unsafe extern "C" fn(*mut c_void, i32) -> *mut c_void =
                    std::mem::transmute(vfn(engine, ENGINE_GET_CONTROLLER));
                let object = get(engine, pipe);
                let vt = if object.is_null() {
                    0
                } else {
                    *(object as *const usize)
                };
                let names = if vt >= base && vt < base + image.len() {
                    scan_vtable_names(image, base, vt - base)
                } else {
                    HashMap::new()
                };
                if CONTROLLER_METHODS.iter().all(|m| names.contains_key(*m)) {
                    Some((object, names))
                } else {
                    log("rpt: IClientController not found; pads cannot be moved from the window");
                    None
                }
            };

            let host_steam = match crate::steam::active_user() {
                0 => 0,
                account => STEAM_ID_BASE + account as u64,
            };

            Ok(Self {
                rcm,
                names,
                pipe,
                bget,
                bfree,
                appid,
                desktop_stream,
                host_steam,
                guests: Vec::new(),
                max_invited_guest: 0,
                want: inputs,
                guest_connected: false,
                overlay_refreshed: false,
                bitrate_override: None,
                friends: SteamFriends::open(client, user, pipe),
                window_watch: None,
                sent_friends: None,
                pending_invites: Vec::new(),
                controller,
                pads: HashMap::new(),
            })
        }
    }

    /// Send the friend list to the window when it changed since the last time.
    fn publish_friends(&mut self) {
        let Some(friends) = &self.friends else {
            return;
        };
        match friends.list() {
            Some(list) if self.sent_friends.as_ref() != Some(&list) => {
                if self.sent_friends.is_none() {
                    log(&format!("rpt: {} Steam friends", list.len()));
                }
                emit(HostEvent::Friends(list.clone()));
                self.sent_friends = Some(list);
            }
            Some(_) => {}
            None => {
                log("rpt: ISteamFriends answers do not add up; keeping the cached friend list");
                self.friends = None;
            }
        }
    }

    fn method(&self, name: &str) -> Option<*const c_void> {
        if !ipc_callable(name) {
            log(&format!("rpt: {name} only works inside Steam; not called"));
            return None;
        }
        self.names.get(name).map(|&i| unsafe { vfn(self.rcm, i) })
    }

    /// Verified on the installed x64 client: this IPC stub serializes one signed i32,
    /// without an AppID or guest argument. Steam persists it as streaming_v2/BitrateOverride.
    /// The call returns void: issuing it is not proof of a negotiated limit or a wire-rate cap.
    fn apply_stream_settings(&mut self, mbps: u32) -> Result<(), String> {
        let kbps = crate::config::Config::stream_bitrate_kbps(mbps).map_err(|e| e.to_string())?;
        let account = crate::steam::active_user();
        if account == 0 {
            return if kbps.is_none() {
                Ok(())
            } else {
                Err("No signed-in Steam user for the bitrate override".into())
            };
        }
        let marker = crate::config::Config::config_path()
            .with_file_name(format!("steam-bitrate-{account}.restore"));
        if kbps.is_none() && !marker.try_exists().map_err(|e| e.to_string())? {
            return Ok(());
        }
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(marker.with_extension("lock"))
            .map_err(|e| format!("Cannot open bitrate recovery lock: {e}"))?;
        lock.try_lock()
            .map_err(|e| format!("Cannot claim bitrate recovery lock: {e}"))?;
        let f = self
            .method("SetRemotePlayTogetherBitrateOverride")
            .ok_or_else(|| unsupported("SetRemotePlayTogetherBitrateOverride"))?;
        let set: SetBitrateFn = unsafe { std::mem::transmute(f) };
        let recovered = recover_bitrate_marker(&marker, |previous| {
            unsafe { set(self.rcm, previous) };
            log(&format!(
                "rpt: recovered previous Steam bitrate override {previous} kbps"
            ));
        })
        .map_err(|e| format!("Cannot recover previous Steam bitrate: {e:#}"))?;
        let Some(kbps) = kbps else { return Ok(()) };
        let previous = match recovered {
            Some(previous) => previous,
            None => crate::steam::saved_bitrate_override().map_err(|e| format!("{e:#}"))?,
        };
        save_bitrate_marker(&marker, previous)
            .map_err(|e| format!("Cannot save Steam bitrate for recovery: {e}"))?;
        self.bitrate_override = Some(BitrateOverride {
            rcm: self.rcm,
            set,
            previous,
            marker,
            _session_lock: lock,
        });
        log(&format!(
            "rpt: saved Steam bitrate override: {previous} kbps"
        ));
        unsafe { set(self.rcm, kbps) };
        let message = format!(
            "{}: {mbps} Mbps {}",
            tr("Requested host bitrate limit", "Żądany limit bitrate hosta"),
            tr("per guest", "na gościa")
        );
        log(&format!(
            "rpt: {message}; SetRemotePlayTogetherBitrateOverride({kbps}); negotiation unverified"
        ));
        status(message);
        Ok(())
    }

    fn call_void(&self, name: &str) {
        if let Some(f) = self.method(name) {
            let f: unsafe extern "C" fn(*mut c_void) = unsafe { std::mem::transmute(f) };
            unsafe { f(self.rcm) }
        }
    }

    fn call_void_u32(&self, name: &str, arg: u32) {
        if let Some(f) = self.method(name) {
            let f: unsafe extern "C" fn(*mut c_void, u32) = unsafe { std::mem::transmute(f) };
            unsafe { f(self.rcm, arg) }
        }
    }

    fn call_void_bool(&self, name: &str, arg: bool) {
        if let Some(f) = self.method(name) {
            let f: unsafe extern "C" fn(*mut c_void, u8) = unsafe { std::mem::transmute(f) };
            unsafe { f(self.rcm, u8::from(arg)) }
        }
    }

    fn call_u32(&self, name: &str) -> u32 {
        self.method(name).map_or(0, |f| {
            let f: unsafe extern "C" fn(*mut c_void) -> u32 = unsafe { std::mem::transmute(f) };
            unsafe { f(self.rcm) }
        })
    }

    fn call_u32_u32(&self, name: &str, arg: u32) -> u32 {
        self.method(name).map_or(0, |f| {
            let f: unsafe extern "C" fn(*mut c_void, u32) -> u32 =
                unsafe { std::mem::transmute(f) };
            unsafe { f(self.rcm, arg) }
        })
    }

    /// Id of the group we host for our AppID (0 if none). Current client builds key groups by
    /// AppID; older ones took no argument and ignore the extra register.
    fn group(&self) -> u32 {
        self.call_u32_u32("GetLocalRemotePlayTogetherGroupID", self.appid)
    }

    fn show_overlay(&self) {
        self.call_void_u32("ShowRemotePlayTogetherUI", self.appid);
    }

    /// Drain the callback pipe, copying each payload out before Steam frees it.
    fn poll(&mut self) -> Vec<(i32, Vec<u8>)> {
        let mut out = Vec::new();
        let mut msg = CallbackMsg {
            user: 0,
            id: 0,
            param: std::ptr::null(),
            size: 0,
        };
        unsafe {
            while (self.bget)(self.pipe, &mut msg) != 0 {
                let len = (msg.size.max(0) as usize).min(MAX_CALLBACK_PAYLOAD);
                let payload = if msg.param.is_null() || len == 0 {
                    Vec::new()
                } else {
                    std::slice::from_raw_parts(msg.param, len).to_vec()
                };
                out.push((msg.id, payload));
                (self.bfree)(self.pipe);
            }
        }
        out
    }

    fn pump(&mut self, duration: Duration) {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            let callbacks = self.poll();
            if callbacks.is_empty() {
                std::thread::sleep(Duration::from_millis(25));
            }
            for (id, payload) in callbacks {
                self.handle_callback(id, &payload);
            }
        }
    }

    fn handle_callback(&mut self, id: i32, payload: &[u8]) {
        if id == CB_INVITE_RESULT {
            log_head(id, payload, INVITE_URL_OFFSET);
            if let Some(answer) = parse_invite_result(payload) {
                self.answer_invite(answer);
            }
        }
        if !(CB_REMOTE_PLAY_FIRST..CB_REMOTE_PLAY_LAST).contains(&id) || id == CB_INVITE_RESULT {
            return;
        }
        if !CB_GROUP_REFRESH.contains(&id) {
            let hex: String = payload
                .iter()
                .take(64)
                .map(|b| format!("{b:02x}"))
                .collect();
            log(&format!(
                "rpt: callback {id} ({} bytes): {hex}",
                payload.len()
            ));
        }
        if id == CB_CONTROLLER_INDEX
            && let Some((slot, steam, guest)) = parse_pad(payload, self.group())
            && self.pads.insert(slot, (steam, guest)) != Some((steam, guest))
        {
            emit(HostEvent::Pad { slot, steam, guest });
        }
        if id == CB_STREAM_ACTIVE && !self.guest_connected {
            self.guest_connected = true;
            emit(HostEvent::GuestConnected);
        }
        let mut found = scan_guests(payload, self.group(), self.host_steam);
        if id == CB_STREAM_ACTIVE
            && let Some(guest) = streaming_guest(payload, self.group(), self.host_steam)
            && !found.iter().any(|g| g.steam == guest.steam)
        {
            found.push(guest);
        }
        self.discover_guests(found);
        if CB_MEMBERSHIP.contains(&id) {
            let refresh = !self.overlay_refreshed;
            self.publish_group(refresh);
        }
    }

    fn discover_guests(&mut self, guests: Vec<Guest>) {
        let mut changed = false;
        for found in guests {
            match self.guests.iter_mut().find(|g| g.steam == found.steam) {
                Some(g) if g.guest_id != found.guest_id => {
                    g.guest_id = found.guest_id;
                    changed = true;
                }
                Some(_) => {}
                None => {
                    let slot = self.guests.len() as u32 + 1;
                    emit(HostEvent::Player {
                        slot,
                        steam: found.steam,
                        name: format!("{} {slot}", tr("Player", "Gracz")),
                    });
                    self.guests.push(found);
                    changed = true;
                }
            }
        }
        if changed {
            self.apply_inputs();
        }
    }

    /// Publish group membership so a connected guest's stream is registered as a player.
    fn publish_group(&mut self, refresh_overlay: bool) {
        self.call_void("UpdateRemotePlayTogetherGroups");
        let group = self.group();
        if group != 0 {
            self.call_void_u32("UpdateRemotePlayTogetherGroup", group);
        }
        if refresh_overlay {
            self.show_overlay();
            self.overlay_refreshed = true;
        }
    }

    fn set_inputs_for(&self, steam: u64, guest_id: u32, group: u32) {
        let player = RemotePlayPlayer {
            steam_id: steam,
            guest_id,
            group_id: group,
            ..Default::default()
        };
        for (name, on) in input_changes(self.want) {
            if let Some(f) = self.method(name) {
                let f: unsafe extern "C" fn(*mut c_void, *const RemotePlayPlayer, u8) =
                    unsafe { std::mem::transmute(f) };
                unsafe { f(self.rcm, &player, u8::from(on)) }
            }
        }
    }

    /// Same effect as the keyboard/mouse/controller icons in the overlay. Re-applied on a
    /// heartbeat because Steam resets these on its own.
    fn apply_inputs(&self) {
        let group = self.group();
        if group == 0 {
            return;
        }
        for (steam, guest_id) in input_targets(self.max_invited_guest, &self.guests) {
            self.set_inputs_for(steam, guest_id, group);
        }
    }

    fn create_group(&mut self) -> Result<u32, String> {
        let existing = self.group();
        if existing != 0 {
            return Ok(existing);
        }
        let accepted = self.call_u32_u32("BCreateRemotePlayGroup", self.appid) & 0xff != 0;
        log(&format!(
            "rpt: BCreateRemotePlayGroup({}) = {accepted}",
            self.appid
        ));
        // The id is allocated asynchronously
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            self.pump(Duration::from_millis(150));
            let group = self.group();
            if group != 0 {
                return Ok(group);
            }
        }
        Err(tr(
            "Steam did not create a Remote Play Together group",
            "Steam nie utworzył grupy Remote Play Together",
        )
        .into())
    }

    /// Create one guest slot in the live group, addressed to `steam` (a SteamID64) or, with 0,
    /// to whoever opens the join link. `None` when there is no group; otherwise whether Steam
    /// accepted the call.
    fn create_invite(&mut self, steam: u64) -> Option<bool> {
        let group = self.group();
        if group == 0 {
            emit(HostEvent::Error(
                tr(
                    "There is no active Remote Play Together group",
                    "Brak aktywnej grupy Remote Play Together",
                )
                .into(),
            ));
            return None;
        }
        let guest_id = if steam == 0 {
            self.call_u32("GetAvailableRemotePlayTogetherGuestID")
        } else {
            0
        };
        let guest_id = invite_guest_id(steam, guest_id);
        self.max_invited_guest = self.max_invited_guest.max(guest_id);

        let player = RemotePlayPlayer {
            steam_id: steam,
            guest_id,
            group_id: group,
            ..Default::default()
        };
        let created = self
            .method("BCreateRemotePlayInviteAndSession")
            .is_some_and(|f| {
                let f: unsafe extern "C" fn(*mut c_void, *const RemotePlayPlayer, u32) -> u8 =
                    unsafe { std::mem::transmute(f) };
                unsafe { f(self.rcm, &player, self.appid) != 0 }
            });
        log(&format!(
            "rpt: BCreateRemotePlayInviteAndSession={created} group={group} guest={guest_id} steam={steam} app={}",
            self.appid
        ));
        Some(created)
    }

    /// Swap the controllers in gamepad slots `a` and `b`, as dragging a controller to another
    /// player in Steam's Remote Play Together window does.
    fn swap_pads(&mut self, a: u32, b: u32) {
        let Some((object, names)) = &self.controller else {
            return;
        };
        let (Some(&counter_ix), Some(&swap_ix)) = (
            names.get("GetGamepadIndexChangeCounter"),
            names.get("BSwapGamepadIndex"),
        ) else {
            return;
        };
        let moved = unsafe {
            let counter: unsafe extern "C" fn(*mut c_void) -> u32 =
                std::mem::transmute(vfn(*object, counter_ix));
            let swap: unsafe extern "C" fn(*mut c_void, u32, i32, i32) -> u8 =
                std::mem::transmute(vfn(*object, swap_ix));
            swap(*object, counter(*object), a as i32, b as i32) != 0
        };
        log(&format!("rpt: BSwapGamepadIndex({a}, {b}) = {moved}"));
        if moved {
            self.call_void("OnRemotePlayUIMovedController");
            let (pa, pb) = (self.pads.remove(&a), self.pads.remove(&b));
            for (slot, owner) in [(b, pa), (a, pb)] {
                if let Some((steam, guest)) = owner {
                    self.pads.insert(slot, (steam, guest));
                }
                let (steam, guest) = owner.unwrap_or((0, 0));
                emit(HostEvent::Pad { slot, steam, guest });
            }
        } else {
            emit(HostEvent::Error(
                tr(
                    "Steam did not move the controller",
                    "Steam nie przeniósł kontrolera",
                )
                .into(),
            ));
        }
    }

    /// Steam's answer to a friend invite: tell the window it went out, or why not and drop the
    /// slot Steam kept for it.
    fn answer_invite(&mut self, answer: InviteResult) {
        let Some(ix) = self
            .pending_invites
            .iter()
            .position(|(s, _)| *s == answer.steam)
        else {
            return;
        };
        self.pending_invites.remove(ix);
        log(&format!(
            "rpt: invite result {} for {} (group {}, guest {})",
            answer.result, answer.steam, answer.group, answer.guest_id
        ));
        match invite_failure(answer.result) {
            None => emit(HostEvent::Invited(answer.steam)),
            Some(why) => {
                self.cancel_invite(answer.steam, answer.guest_id, answer.group);
                emit(HostEvent::Error(format!(
                    "{}: {why}",
                    tr(
                        "The invite did not go out",
                        "Zaproszenie nie zostało wysłane"
                    )
                )));
            }
        }
    }

    /// Friends whose invite Steam never answered.
    fn expire_invites(&mut self) {
        let before = self.pending_invites.len();
        self.pending_invites
            .retain(|(_, since)| since.elapsed() < INVITE_ANSWER);
        if self.pending_invites.len() < before {
            log("rpt: Steam did not answer a friend invite");
            emit(HostEvent::Error(
                tr(
                    "Steam did not confirm the invite. Send your friend the link instead.",
                    "Steam nie potwierdził zaproszenia. Wyślij znajomemu link.",
                )
                .into(),
            ));
        }
    }

    fn cancel_invite(&self, steam: u64, guest_id: u32, group: u32) {
        let Some(f) = self.method("CancelRemotePlayInviteAndSession") else {
            return;
        };
        let player = RemotePlayPlayer {
            steam_id: steam,
            guest_id,
            group_id: group,
            ..Default::default()
        };
        let f: unsafe extern "C" fn(*mut c_void, *const RemotePlayPlayer) =
            unsafe { std::mem::transmute(f) };
        unsafe { f(self.rcm, &player) }
    }

    /// Invite a Steam friend; Steam delivers it to their chat, no link involved. Whether it went
    /// out is known only from Steam's invite result (see `answer_invite`).
    fn invite_friend(&mut self, steam: u64) {
        match self.create_invite(steam) {
            Some(true) => {
                self.pending_invites.retain(|(s, _)| *s != steam);
                self.pending_invites.push((steam, Instant::now()));
                status(tr("Sending the invite...", "Wysyłanie zaproszenia..."));
            }
            Some(false) => emit(HostEvent::Error(
                tr(
                    "Steam did not send the invite",
                    "Steam nie wysłał zaproszenia",
                )
                .into(),
            )),
            None => {}
        }
        self.pump(Duration::from_millis(300));
    }

    /// Create one guest slot in the live group and wait for its join link.
    fn add_guest_link(&mut self) -> Option<String> {
        self.create_invite(0)?;

        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            let callbacks = self.poll();
            if callbacks.is_empty() {
                std::thread::sleep(Duration::from_millis(30));
            }
            let mut url = None;
            for (id, payload) in callbacks {
                // A friend's invite result may arrive here too; it carries their steam id.
                let link_slot = parse_invite_result(&payload).is_some_and(|r| r.steam == 0);
                if id == CB_INVITE_RESULT && link_slot {
                    url = url.or_else(|| extract_url(&payload));
                }
                self.handle_callback(id, &payload);
            }
            if let Some(url) = url {
                let url = normalize_url(&url);
                emit(HostEvent::Link(url.clone()));
                return Some(url);
            }
        }
        emit(HostEvent::Error(
            tr(
                "Steam did not return an invite link",
                "Steam nie zwrócił linku zaproszenia",
            )
            .into(),
        ));
        None
    }

    /// For a window-only session: has Steam tied the game to our group yet? Steam matches the
    /// game id the overlay registered for a process against the group's, so a bound process is
    /// one whose window Steam captures for guests. Shares the desktop when it never happens.
    fn check_window_bind(&mut self) {
        let Some(watch) = &self.window_watch else {
            return;
        };
        let group = self.group();
        let bound = (group != 0)
            .then(|| {
                let ours = descendants(&process_list(), watch.launcher);
                captured_window_process(&watch.new_stream_log(), &ours, self.appid)
            })
            .flatten();
        match window_bind(bound.is_some(), watch.since.elapsed(), watch.timeout) {
            WindowBind::Waiting => {}
            WindowBind::Bound => {
                log(&format!(
                    "rpt: Steam captures the window of game process {}: guests get the game window",
                    bound.unwrap_or_default()
                ));
                self.window_watch = None;
            }
            WindowBind::FallBack => {
                log(&format!(
                    "rpt: Steam logged no captured window under launcher {} (group {group}) after {} s: sharing the desktop",
                    watch.launcher,
                    watch.timeout.unwrap_or_default().as_secs()
                ));
                self.window_watch = None;
                self.desktop_stream = true;
                self.call_void_bool("SetStreamingDesktopToRemotePlayTogetherEnabled", true);
                emit(HostEvent::Warning(
                    tr(
                        "Steam did not pick up the game window, so guests now see the whole desktop.",
                        "Steam nie przechwycił okna gry, więc goście widzą teraz cały pulpit.",
                    )
                    .into(),
                ));
            }
        }
    }

    /// Steam keeps the host's quality override in its UI process until it is changed again or
    /// Steam restarts, and has no call to read it back. Only this override path sets it, so a
    /// session states it at start (clearing a crashed session's) and puts Automatic back at the end.
    fn set_quality(&self, quality: crate::config::StreamQuality) {
        if !self
            .names
            .contains_key("SetRemotePlayTogetherQualityOverride")
        {
            log("rpt: SetRemotePlayTogetherQualityOverride not found in this Steam build");
            return;
        }
        self.call_void_u32(
            "SetRemotePlayTogetherQualityOverride",
            quality.steam_value() as u32,
        );
        log(&format!(
            "rpt: quality override {quality:?} ({})",
            quality.steam_value()
        ));
    }

    /// Disable guest input and disband the group so guests stop streaming. Exiting alone would
    /// leave Steam's stream alive.
    fn teardown(&mut self) {
        self.want = GuestInputs {
            keyboard: false,
            mouse: false,
            controller: false,
        };
        self.apply_inputs();
        let group = self.group();
        if group != 0 {
            if self.names.contains_key("DisbandRemotePlayTogetherGroup") {
                self.call_void_u32("DisbandRemotePlayTogetherGroup", group);
            } else {
                log(
                    "rpt: DisbandRemotePlayTogetherGroup not found in this Steam build; group left to Steam",
                );
            }
        }
        if let (_, Some(at_end)) = desktop_flag_plan(self.desktop_stream) {
            self.call_void_bool("SetStreamingDesktopToRemotePlayTogetherEnabled", at_end);
        }
        self.set_quality(crate::config::StreamQuality::Automatic);
        self.pump(Duration::from_millis(300));
        self.bitrate_override.take();
    }

    fn run(&mut self, commands: Receiver<HostCommand>, config: &crate::config::Config) {
        let address = format!("{}:{}", config.motion_ip, config.motion_port);
        let mut forward_motion = config.forward_motion;
        let mut motion: Option<crate::motion::Worker> = None;
        let mut last_publish = Instant::now();
        let mut last_friends = Instant::now();
        loop {
            let callbacks = self.poll();
            let idle = callbacks.is_empty();
            for (id, payload) in callbacks {
                self.handle_callback(id, &payload);
            }

            loop {
                match commands.try_recv() {
                    Ok(HostCommand::Stop) | Err(mpsc::TryRecvError::Disconnected) => return,
                    Ok(HostCommand::SetMotion(on)) => forward_motion = on,
                    Ok(HostCommand::AddLink) => {
                        self.add_guest_link();
                    }
                    Ok(HostCommand::Invite(steam)) => self.invite_friend(steam),
                    Ok(HostCommand::ShowInviteUi) => self.show_overlay(),
                    Ok(HostCommand::SwapPads(a, b)) => self.swap_pads(a, b),
                    Ok(HostCommand::SetInput(kind, on)) => {
                        match kind {
                            InputKind::Keyboard => self.want.keyboard = on,
                            InputKind::Mouse => self.want.mouse = on,
                            InputKind::Controller => self.want.controller = on,
                        }
                        self.apply_inputs();
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                }
            }

            let result = if !forward_motion {
                motion = None;
                Ok(())
            } else if let Some(bridge) = &mut motion {
                bridge.update(self.want.controller)
            } else {
                crate::motion::Worker::start(self.appid, &address, self.want.controller)
                    .map(|worker| motion = Some(worker))
            };
            if let Err(e) = result {
                forward_motion = false;
                emit(HostEvent::MotionDisabled);
                let message = format!("Motion forwarding stopped: {e:#}");
                log(&message);
                status(&message);
                motion = None;
            }

            if last_publish.elapsed() > Duration::from_secs(2) {
                self.expire_invites();
                self.check_window_bind();
                self.publish_group(false);
                if self.guest_connected {
                    self.apply_inputs();
                }
                last_publish = Instant::now();
            }
            if last_friends.elapsed() > FRIENDS_REFRESH {
                self.publish_friends();
                last_friends = Instant::now();
            }
            if idle {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// The loaded module as a byte slice (`SizeOfImage` from its PE header).
unsafe fn module_image(base: usize) -> Option<&'static [u8]> {
    unsafe {
        let header = std::slice::from_raw_parts(base as *const u8, 0x1000);
        if header.get(..2)? != b"MZ" {
            return None;
        }
        let pe = read_u32(header, 0x3C)? as usize;
        if header.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        let size = read_u32(header, pe + 0x50)? as usize;
        Some(std::slice::from_raw_parts(base as *const u8, size))
    }
}

/// Entry point of `--host-session`. Returns the process exit code.
/// `launcher` is the overlay launcher's PID for a window-only session of a non-Steam game.
pub fn run_host(
    appid: u32,
    desktop_stream: bool,
    launcher: Option<u32>,
    inputs: GuestInputs,
    bitrate_mbps: u32,
    config: &crate::config::Config,
) -> i32 {
    log(&format!(
        "rpt: host starting appid={appid} desktop_stream={desktop_stream} inputs={inputs:?} bitrate={bitrate_mbps}"
    ));
    status(tr(
        "Connecting to the Steam client...",
        "Łączenie z klientem Steam...",
    ));
    let mut host = match Host::attach(appid, desktop_stream, inputs) {
        Ok(h) => h,
        Err(e) => {
            emit(HostEvent::Error(e));
            return 2;
        }
    };
    // Lives until this function returns: the host shows as playing the game, which Steam's chat
    // needs before it offers Connect on a friend invite (see `presence`).
    let _presence = crate::presence::Presence::start(appid)
        .inspect_err(|e| log(&format!("rpt: warning: no in-game presence: {e:#}")))
        .ok();

    if let Err(e) = host.apply_stream_settings(bitrate_mbps) {
        log(&format!("rpt: warning: could not apply host bitrate: {e}"));
        status(tr(
            "Could not apply the host bitrate limit. Hosting with Steam's current setting.",
            "Nie udało się ustawić limitu bitrate hosta. Sesja użyje bieżącego ustawienia Steam.",
        ));
    }

    // Commands come from the parent over stdin; EOF (parent gone) ends the session.
    let (tx, commands) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if let Some(cmd) = HostCommand::parse(&line)
                && tx.send(cmd).is_err()
            {
                return;
            }
        }
        let _ = tx.send(HostCommand::Stop);
    });

    let enabled = host.call_u32("BIsStreamingEnabled") & 0xff != 0;
    let disabled_by_policy = host.call_u32("BIsStreamingDisabledBySystemPolicy") & 0xff != 0;
    log(&format!(
        "rpt: Remote Play enabled={enabled} disabled_by_policy={disabled_by_policy}"
    ));
    if let Some(warning) = remote_play_off_warning(enabled, disabled_by_policy) {
        emit(HostEvent::Warning(warning.into()));
    }

    // State the flag either way: Steam keeps it for the whole client, so a crashed session would
    // otherwise leave the desktop shared in a later window-only one.
    let (at_start, _) = desktop_flag_plan(desktop_stream);
    let before = host.call_u32("BStreamingDesktopToRemotePlayTogetherEnabled") & 0xff != 0;
    host.call_void_bool("SetStreamingDesktopToRemotePlayTogetherEnabled", at_start);
    log(&format!("rpt: desktop stream flag {before} -> {at_start}"));

    status(tr(
        "Creating the Remote Play Together group...",
        "Tworzenie grupy Remote Play Together...",
    ));
    let group = match host.create_group() {
        Ok(g) => g,
        Err(e) => {
            emit(HostEvent::Error(e));
            host.teardown();
            return 5;
        }
    };
    log(&format!("rpt: group {group} live"));
    host.set_quality(config.stream_quality);
    if let (false, Some(launcher)) = (desktop_stream, launcher) {
        host.window_watch = Some(WindowWatch::new(
            launcher,
            window_bind_timeout(config.window_bind_timeout_secs),
        ));
    }

    status(tr(
        "Creating the invite link...",
        "Tworzenie linku zaproszenia...",
    ));
    host.add_guest_link();
    host.show_overlay();
    host.publish_friends();
    emit(HostEvent::Ready);

    host.run(commands, config);

    status(tr("Ending the session...", "Kończenie sesji..."));
    host.teardown();
    emit(HostEvent::Stopped);
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three_input_permissions_are_written() {
        let want = GuestInputs {
            keyboard: true,
            mouse: false,
            controller: true,
        };
        assert_eq!(
            input_changes(want),
            [
                ("SetPerUserKeyboardInputEnabled", true),
                ("SetPerUserMouseInputEnabled", false),
                ("SetPerUserControllerInputEnabled", true),
            ]
        );
    }

    #[test]
    fn methods_steam_refuses_over_ipc_are_never_called() {
        // Calling it over the pipe hung the session host on Windows (STOP never answered).
        assert!(!ipc_callable("GetPerUserInputSettings"));
        assert!(ipc_callable("SetPerUserKeyboardInputEnabled"));
        assert!(ipc_callable("GetRemotePlayTogetherGroupIDForOverlayPID"));
    }

    #[test]
    fn remote_play_turned_off_in_steam_or_by_policy_is_reported_and_policy_wins() {
        assert_eq!(remote_play_off_warning(true, false), None);
        let off = remote_play_off_warning(false, false).unwrap();
        assert!(off.contains("Enable Remote Play") || off.contains("Włącz Remote Play"));
        let policy = remote_play_off_warning(false, true).unwrap();
        assert!(policy.contains("policy") || policy.contains("zasady"));
        assert_eq!(remote_play_off_warning(true, true), Some(policy));
    }

    #[test]
    fn a_window_only_session_falls_back_to_the_desktop_only_when_steam_never_binds_the_game() {
        let t = window_bind_timeout(45);
        assert_eq!(t, Some(Duration::from_secs(45)));
        assert_eq!(window_bind(false, Duration::ZERO, t), WindowBind::Waiting);
        assert_eq!(
            window_bind(false, Duration::from_millis(44_999), t),
            WindowBind::Waiting
        );
        assert_eq!(
            window_bind(false, Duration::from_secs(45), t),
            WindowBind::FallBack
        );
        assert_eq!(
            window_bind(true, Duration::from_secs(90), t),
            WindowBind::Bound
        );
        let never = window_bind_timeout(0);
        assert_eq!(never, None, "0 in the config never falls back");
        assert_eq!(
            window_bind(false, Duration::from_secs(3600), never),
            WindowBind::Waiting
        );
    }

    #[test]
    fn the_game_is_looked_for_under_the_launcher_at_any_depth_but_not_in_the_launcher() {
        // 10 launcher -> 11 game launcher -> 12 game; 20 unrelated; 13 child of the game.
        let list = [
            (1, 0),
            (10, 1),
            (11, 10),
            (12, 11),
            (13, 12),
            (20, 1),
            (21, 20),
        ];
        let mut found = descendants(&list, 10);
        found.sort();
        assert_eq!(found, vec![11, 12, 13]);
        assert!(descendants(&list, 99).is_empty());
        // A process listed as its own parent (pid 0 on Windows) does not loop.
        assert_eq!(descendants(&[(0, 0), (4, 0)], 0), vec![4]);
    }

    #[test]
    fn a_window_only_session_turns_the_desktop_stream_off_at_start() {
        // A previous session may have died with the client-wide flag on.
        assert_eq!(desktop_flag_plan(false), (false, None));
        assert_eq!(desktop_flag_plan(true), (true, Some(false)));
    }

    #[test]
    fn the_friend_list_is_not_written_to_the_log() {
        use crate::session::{FriendState, Presence};
        let ev = HostEvent::Friends(vec![FriendState {
            steam: STEAM_ID_BASE + 5,
            name: "Zosia".into(),
            presence: Presence::Online,
        }]);
        let logged = log_line(&ev, &ev.to_line()).into_owned();
        assert_eq!(logged, "FRIENDS (1 friends, not logged)");
        let ev = HostEvent::Status("Remote Play ready".into());
        assert_eq!(log_line(&ev, &ev.to_line()), ev.to_line());
    }

    #[test]
    fn bitrate_is_restored_on_scope_exit_and_unwind() {
        use std::sync::atomic::{AtomicI32, Ordering};
        unsafe extern "C" fn set_value(ptr: *mut c_void, value: i32) {
            unsafe { &*ptr.cast::<AtomicI32>() }.store(value, Ordering::SeqCst);
        }
        for unwind in [false, true] {
            let marker = std::env::temp_dir().join(format!(
                "rpf-bitrate-test-{}-{unwind}.restore",
                std::process::id()
            ));
            let lock_path = marker.with_extension("lock");
            let lock = std::fs::File::create(&lock_path).unwrap();
            save_bitrate_marker(&marker, 75000).unwrap();
            let value = AtomicI32::new(75000);
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let _guard = BitrateOverride {
                    rcm: (&value as *const AtomicI32).cast_mut().cast(),
                    set: set_value,
                    previous: value.load(Ordering::SeqCst),
                    marker: marker.clone(),
                    _session_lock: lock,
                };
                value.store(50000, Ordering::SeqCst);
                assert_eq!(value.load(Ordering::SeqCst), 50000);
                assert!(!unwind, "simulate startup failure after applying override");
            }));
            assert_eq!(result.is_err(), unwind);
            assert_eq!(value.load(Ordering::SeqCst), 75000);
            assert!(!marker.exists());
            std::fs::remove_file(lock_path).unwrap();
        }
    }

    #[test]
    fn stale_marker_restores_once_and_is_removed() {
        let marker = std::env::temp_dir().join(format!(
            "rpf-stale-bitrate-test-{}.restore",
            std::process::id()
        ));
        save_bitrate_marker(&marker, -1).unwrap();
        let mut current = 50000;
        assert_eq!(
            recover_bitrate_marker(&marker, |prior| current = prior).unwrap(),
            Some(-1)
        );
        assert_eq!(current, -1);
        assert_eq!(
            recover_bitrate_marker(&marker, |_| panic!("already recovered")).unwrap(),
            None
        );
    }

    const BASE: usize = 0x1_8000_0000;

    fn put(image: &mut [u8], off: usize, bytes: &[u8]) {
        image[off..off + bytes.len()].copy_from_slice(bytes);
    }

    /// `lea reg, [rip+disp]` at `at` pointing to `target`.
    fn lea(image: &mut [u8], at: usize, prefix: [u8; 3], target: usize) {
        let disp = (target as i64 - (at as i64 + 7)) as i32;
        put(image, at, &prefix);
        put(image, at + 3, &disp.to_le_bytes());
    }

    fn fake_image() -> Vec<u8> {
        let mut image = vec![0u8; 0x1000];
        // vtable at 0x100: two stubs, then a pointer outside the module
        put(&mut image, 0x100, &((BASE + 0x200) as u64).to_le_bytes());
        put(&mut image, 0x108, &((BASE + 0x300) as u64).to_le_bytes());
        put(&mut image, 0x110, &0x7FFF_0000_0000u64.to_le_bytes());
        put(&mut image, 0x118, &((BASE + 0x200) as u64).to_le_bytes());
        // stub 0: some prologue, then lea rax,[rip+..] -> name
        put(&mut image, 0x200, &[0x48, 0x89, 0x5C, 0x24, 0x08, 0x57]);
        lea(&mut image, 0x206, [0x48, 0x8D, 0x05], 0x800);
        put(&mut image, 0x800, b"BCreateRemotePlayGroup\0");
        // stub 1: first lea targets a string with a space (rejected), second is the name
        lea(&mut image, 0x300, [0x48, 0x8D, 0x15], 0x900);
        put(&mut image, 0x900, b"not a name\0");
        lea(&mut image, 0x310, [0x4C, 0x8D, 0x0D], 0x840);
        put(&mut image, 0x840, b"GetLocalRemotePlayTogetherGroupID\0");
        image
    }

    #[test]
    fn stub_name_follows_rip_relative_lea() {
        let image = fake_image();
        assert_eq!(
            stub_name(&image, 0x200).as_deref(),
            Some("BCreateRemotePlayGroup")
        );
        assert_eq!(
            stub_name(&image, 0x300).as_deref(),
            Some("GetLocalRemotePlayTogetherGroupID")
        );
    }

    #[test]
    fn stub_name_none_without_string_and_at_image_end() {
        let image = vec![0xCCu8; 0x400];
        assert_eq!(stub_name(&image, 0x10), None);
        assert_eq!(stub_name(&image, 0x3FE), None);
    }

    #[test]
    fn stub_name_rejects_out_of_image_target() {
        let mut image = vec![0u8; 0x400];
        put(&mut image, 0x10, &[0x48, 0x8D, 0x05]);
        put(&mut image, 0x13, &0x7000_0000i32.to_le_bytes());
        assert_eq!(stub_name(&image, 0x10), None);
    }

    #[test]
    fn vtable_scan_maps_names_and_stops_at_foreign_pointer() {
        let image = fake_image();
        let map = scan_vtable_names(&image, BASE, 0x100);
        assert_eq!(map.len(), 2);
        assert_eq!(map["BCreateRemotePlayGroup"], 0);
        assert_eq!(map["GetLocalRemotePlayTogetherGroupID"], 1);
    }

    /// Head of a real 1100028 payload for a link slot (guest 1, group 5, OK, game 480), client
    /// 1794536281; the join URL after it is made up.
    fn real_invite_result() -> Vec<u8> {
        let head = "0000000000000000010000000500000000000000000000000000000000000000\
                    0000000001000000e001000000000000";
        let mut payload: Vec<u8> = (0..head.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&head[i..i + 2], 16).unwrap())
            .collect();
        payload.extend_from_slice(b"https://s.team/remoteplay/connect/AbCd12\0");
        payload.resize(1072, 0);
        payload
    }

    #[test]
    fn url_at_known_offset() {
        assert_eq!(
            extract_url(&real_invite_result()).as_deref(),
            Some("https://s.team/remoteplay/connect/AbCd12")
        );
    }

    #[test]
    fn invite_result_layout_matches_steam() {
        assert_eq!(
            parse_invite_result(&real_invite_result()),
            Some(InviteResult {
                steam: 0,
                guest_id: 1,
                group: 5,
                result: 1
            })
        );
        let mut friend = real_invite_result();
        friend[..8].copy_from_slice(&76561198000000001u64.to_le_bytes());
        friend[8..12].copy_from_slice(&0u32.to_le_bytes());
        friend[36..40].copy_from_slice(&6u32.to_le_bytes());
        let parsed = parse_invite_result(&friend).unwrap();
        assert_eq!(
            (parsed.steam, parsed.guest_id, parsed.result),
            (76561198000000001, 0, 6)
        );
        assert_eq!(parse_invite_result(&friend[..39]), None);
    }

    #[test]
    fn a_captured_game_window_is_read_from_steams_stream_log() {
        // Real lines from Steam's logs\streaming_log.txt, client 1794536281.
        let log = "[2026-12-15 20:52:32][2135.607831] Adding process 5804 for gameID 480\n\
                   [2026-12-15 20:52:44][2147.642117] Setting capture only gameID to 480\n\
                   [2026-12-15 20:52:44][2147.645460] Adding window 853580 (1) for process 5804 and gameID 480\n";
        assert_eq!(captured_window_process(log, &[6472, 5804], 480), Some(5804));
        assert_eq!(captured_window_process(log, &[6472], 480), None, "not ours");
        assert_eq!(
            captured_window_process(log, &[5804], 4000),
            None,
            "other game"
        );
        let only_process = "[x][1] Adding process 5804 for gameID 480\n";
        assert_eq!(captured_window_process(only_process, &[5804], 480), None);
        let removed = "[x][1] Adding window 1 (1) for process 58040 and gameID 480\n";
        assert_eq!(
            captured_window_process(removed, &[5804], 480),
            None,
            "whole pid only"
        );
    }

    #[test]
    fn friends_are_invited_by_account_and_links_by_guest_id() {
        assert_eq!(invite_guest_id(76561198000000001, 3), 0);
        assert_eq!(invite_guest_id(0, 3), 3);
        assert_eq!(invite_guest_id(0, 0), 1);
    }

    #[test]
    fn only_an_ok_invite_counts_as_sent() {
        assert_eq!(invite_failure(1), None);
        for failed in [2, 3, 6, 7, 8, 9, 42] {
            assert!(invite_failure(failed).is_some(), "{failed}");
        }
    }

    #[test]
    fn url_found_when_struct_layout_moves() {
        let mut payload = vec![0u8; 200];
        put(&mut payload, 56, &[1, 2, 3, 0]);
        put(&mut payload, 72, b"https://s.team/remoteplay/connect/9\0");
        assert_eq!(
            extract_url(&payload).as_deref(),
            Some("https://s.team/remoteplay/connect/9")
        );
        assert_eq!(extract_url(&[0u8; 200]), None);
        assert_eq!(extract_url(&[]), None);
    }

    #[test]
    fn url_normalization() {
        assert_eq!(normalize_url("s.team/p/abcd"), "https://s.team/p/abcd");
        assert_eq!(normalize_url("//s.team/p/abcd"), "https://s.team/p/abcd");
        assert_eq!(
            normalize_url(" https://s.team/p/abcd "),
            "https://s.team/p/abcd"
        );
        assert_eq!(
            normalize_url("steam://remoteplay/connect/1"),
            "steam://remoteplay/connect/1"
        );
    }

    fn player(steam: u64, guest: u32, group: u32) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&steam.to_le_bytes());
        b.extend_from_slice(&guest.to_le_bytes());
        b.extend_from_slice(&group.to_le_bytes());
        b
    }

    /// Head of a real 1100042 (stream active) payload for a friend invited by account: steam id,
    /// guest 0, group 0x11; the steam id here is made up.
    /// Callback 1100030 as Steam sent it in a live session (client 1794536281): the host's
    /// account, guest 0, group 0x12, its controller in slot 1.
    fn real_controller_index() -> Vec<u8> {
        let hex = "304a6541010010010000000012000000000000000000000000000000\
                   000000000000000001000000";
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn a_controller_slot_is_read_from_steams_callback() {
        let payload = real_controller_index();
        assert_eq!(payload.len(), 40);
        assert_eq!(parse_pad(&payload, 0x12), Some((1, 76561199057422896, 0)));
        // Another session's group, no live group, and a cut payload are not ours.
        assert_eq!(parse_pad(&payload, 0x11), None);
        assert_eq!(parse_pad(&payload, 0), None);
        assert_eq!(parse_pad(&payload[..36], 0x12), None);
        let mut far = payload.clone();
        far[36] = 40;
        assert_eq!(parse_pad(&far, 0x12), None);
    }

    fn stream_active_from_invited_friend(steam: u64) -> Vec<u8> {
        let mut payload = player(steam, 0, 0x11);
        payload.resize(44, 0);
        payload[40..44].copy_from_slice(&[0x00, 0x00, 0x80, 0x3f]);
        payload
    }

    #[test]
    fn a_friend_invited_by_account_is_a_guest_once_streaming() {
        let host = STEAM_ID_BASE + 111;
        let friend = STEAM_ID_BASE + 222;
        let payload = stream_active_from_invited_friend(friend);
        // The scan skips guest id 0 (the invite-created callback carries the same triple) ...
        assert!(scan_guests(&payload, 0x11, host).is_empty());
        // ... the stream-active callback names the guest that is actually streaming.
        assert_eq!(
            streaming_guest(&payload, 0x11, host),
            Some(Guest {
                steam: friend,
                guest_id: 0
            })
        );
        // Input permissions then go to that identity.
        assert_eq!(
            input_targets(
                1,
                &[Guest {
                    steam: friend,
                    guest_id: 0
                }]
            ),
            vec![(0, 1), (friend, 0)]
        );
        assert_eq!(streaming_guest(&payload, 0x12, host), None, "other group");
        assert_eq!(streaming_guest(&payload, 0x11, friend), None, "the host");
        assert_eq!(streaming_guest(&payload, 0, host), None, "no group");
        assert_eq!(
            streaming_guest(&player(0, 1, 0x11), 0x11, host),
            None,
            "link slot"
        );
        assert_eq!(streaming_guest(&payload[..15], 0x11, host), None);
    }

    #[test]
    fn guests_found_only_in_live_group() {
        let host = STEAM_ID_BASE + 111;
        let friend = STEAM_ID_BASE + 222;
        let mut payload = vec![0u8; 8];
        payload.extend(player(host, 1, 7)); // host itself
        payload.extend(player(friend, 2, 7)); // real guest
        payload.extend(player(STEAM_ID_BASE + 333, 3, 9)); // other group
        payload.extend(player(0, 1, 7)); // unclaimed link slot
        payload.extend(player(friend, 2, 7)); // duplicate

        assert_eq!(
            scan_guests(&payload, 7, host),
            vec![Guest {
                steam: friend,
                guest_id: 2
            }]
        );
    }

    #[test]
    fn invite_created_callback_is_not_a_guest() {
        // Real 1100011 payload head from Steam when a link slot is created (guest 1, group 3)
        let hex = "01000000000000000000000001000000030000000000000000000000000000000000000000000000d2c4040000000000030000000101010000187d6cf3010000";
        let payload: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        assert!(scan_guests(&payload, 3, STEAM_ID_BASE + 111).is_empty());
    }

    #[test]
    fn guests_none_without_group_or_on_short_payload() {
        let payload = player(STEAM_ID_BASE + 222, 1, 7);
        assert!(scan_guests(&payload, 0, 0).is_empty());
        assert!(scan_guests(&payload[..12], 7, 0).is_empty());
        assert!(scan_guests(&[], 7, 0).is_empty());
    }

    #[test]
    fn claimed_link_slot_is_addressed_only_by_its_account() {
        let friend = STEAM_ID_BASE + 222;
        assert_eq!(input_targets(2, &[]), vec![(0, 1), (0, 2)]);
        assert_eq!(
            input_targets(
                2,
                &[Guest {
                    steam: friend,
                    guest_id: 1
                }]
            ),
            vec![(0, 2), (friend, 1)]
        );
        assert_eq!(input_targets(0, &[]), vec![]);
    }

    #[test]
    fn remote_play_player_layout() {
        assert_eq!(std::mem::size_of::<RemotePlayPlayer>(), 40);
    }
}
