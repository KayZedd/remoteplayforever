use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::i18n::tr;
use crate::session::{GuestInputs, HostCommand, HostEvent, Session};

/// AppID a Remote Play Together session is labelled with when the game is not a Steam app.
/// Every account has it (Spacewar, Valve's public test app); nothing is installed. The game runs
/// with the Steam overlay registered under this id (see `overlay.rs`), which is what routes
/// Steam Input and guest controllers into it. Video is the desktop stream.
pub const NON_STEAM_SESSION_APPID: u32 = 480;

const STEAM_LAUNCH_TIMEOUT: Duration = Duration::from_secs(180);
/// Time for the game to create its window before the session is opened on top of it.
const GAME_WARMUP: Duration = Duration::from_secs(4);
/// A non-Steam process that exits this fast was most likely a launcher handing off to the real game.
const LAUNCHER_HANDOFF: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(300);

pub fn get_log_path() -> PathBuf {
    // Tests log too; their made-up games and bitrates must not land in the user's log,
    // whose tail goes into diagnostic reports.
    let base = if cfg!(test) {
        std::env::temp_dir().join("rpf-test")
    } else {
        std::env::var("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir())
    };
    let dir = base.join("RemotePlayForever");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("launch.log")
}

/// Logs above this size are moved to `launch.log.old` so the file cannot grow without bound.
const MAX_LOG_BYTES: u64 = 1024 * 1024;

/// Moves `path` to `path` + `.old` (replacing an older copy) when it is larger than `max_bytes`.
/// Returns whether it rotated.
fn rotate_log(path: &Path, max_bytes: u64) -> bool {
    let too_big = std::fs::metadata(path).is_ok_and(|m| m.len() > max_bytes);
    if !too_big {
        return false;
    }
    let mut old = path.as_os_str().to_owned();
    old.push(".old");
    std::fs::rename(path, PathBuf::from(old)).is_ok()
}

pub fn log(msg: &str) {
    use std::io::Write;
    let path = get_log_path();
    rotate_log(&path, MAX_LOG_BYTES);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{now}] {msg}");
        let _ = f.flush();
    }
}

/// How a target gets started and which AppID its Remote Play Together session is bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchPlan {
    /// Installed Steam game: Steam launches it under its own AppID (own license, overlay, DRM).
    SteamApp { appid: u32 },
    /// Anything else: started with the Steam overlay, shared by streaming the desktop.
    External,
}

impl LaunchPlan {
    pub fn for_target(target: &Path) -> Self {
        match crate::steam::detect_target_steam_appid(target) {
            Some(appid) => LaunchPlan::SteamApp { appid },
            None => LaunchPlan::External,
        }
    }

    pub fn session_appid(&self) -> u32 {
        match self {
            LaunchPlan::SteamApp { appid } => *appid,
            LaunchPlan::External => NON_STEAM_SESSION_APPID,
        }
    }

    /// Whether guests get the whole desktop: for a non-Steam game, unless `window_stream`
    /// (experimental) asks Steam to capture the game through the overlay loaded into it.
    pub fn desktop_stream(&self, window_stream: bool) -> bool {
        matches!(self, LaunchPlan::External) && !window_stream
    }
}

/// Paths arrive from text fields, drag & drop and shell verbs: strip quotes and stray separators.
pub fn clean_target_path(raw: &Path) -> PathBuf {
    let cleaned = raw
        .to_string_lossy()
        .trim()
        .trim_matches('"')
        .trim_matches('\'')
        .trim()
        .trim_end_matches('\\')
        .trim_end_matches('/')
        .to_string();
    PathBuf::from(cleaned)
}

/// A game launch with its Remote Play Together session, running on a background thread.
pub struct ActiveLaunch {
    events: Receiver<HostEvent>,
    commands: Sender<HostCommand>,
    pub plan: LaunchPlan,
    pub game_name: String,
}

impl ActiveLaunch {
    /// Pending events, plus whether the launch is over (`HostEvent::Stopped` is always last).
    pub fn poll(&self) -> (Vec<HostEvent>, bool) {
        let mut events = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(ev) => events.push(ev),
                Err(TryRecvError::Empty) => return (events, false),
                Err(TryRecvError::Disconnected) => return (events, true),
            }
        }
    }

    /// Block until the next event; `None` once the launch is over.
    pub fn wait_event(&self) -> Option<HostEvent> {
        self.events.recv().ok()
    }

    pub fn send(&self, cmd: HostCommand) {
        let _ = self.commands.send(cmd);
    }

    /// A launch that starts nothing and plays back `script`, each event after its delay
    /// (`--demo`). `AddLink` answers with `make_link(n)`, `Invite` with `Invited`, `SwapPads` with
    /// the two slots' `Pad` events swapped; `Stop` ends it with `Stopped`.
    pub fn scripted(
        plan: LaunchPlan,
        game_name: String,
        script: Vec<(Duration, HostEvent)>,
        make_link: fn(u32) -> String,
    ) -> ActiveLaunch {
        let (event_tx, events) = mpsc::channel();
        let (commands, command_rx) = mpsc::channel::<HostCommand>();
        std::thread::spawn(move || {
            let mut links = 0;
            // Who holds each pad slot, from the script's `Pad` events.
            let pads = std::cell::RefCell::new(std::collections::HashMap::new());
            // Handles commands until `deadline`; false once the launch should stop.
            let mut serve = |deadline: Option<Instant>| loop {
                let cmd = match deadline {
                    Some(d) => {
                        match command_rx.recv_timeout(d.saturating_duration_since(Instant::now())) {
                            Ok(cmd) => cmd,
                            Err(mpsc::RecvTimeoutError::Timeout) => return true,
                            Err(mpsc::RecvTimeoutError::Disconnected) => return false,
                        }
                    }
                    None => match command_rx.recv() {
                        Ok(cmd) => cmd,
                        Err(_) => return false,
                    },
                };
                match cmd {
                    HostCommand::Stop => return false,
                    HostCommand::AddLink => {
                        links += 1;
                        let _ = event_tx.send(HostEvent::Link(make_link(links)));
                    }
                    HostCommand::Invite(steam) => {
                        let _ = event_tx.send(HostEvent::Invited(steam));
                    }
                    HostCommand::SwapPads(a, b) => {
                        let mut pads = pads.borrow_mut();
                        let (pa, pb) = (pads.remove(&a), pads.remove(&b));
                        for (slot, owner) in [(b, pa), (a, pb)] {
                            if let Some((steam, guest)) = owner {
                                pads.insert(slot, (steam, guest));
                            }
                            let (steam, guest) = owner.unwrap_or((0, 0));
                            let _ = event_tx.send(HostEvent::Pad { slot, steam, guest });
                        }
                    }
                    HostCommand::ShowInviteUi
                    | HostCommand::SetMotion(_)
                    | HostCommand::SetInput(..) => {}
                }
            };
            let mut running = true;
            for (delay, event) in script {
                running = serve(Some(Instant::now() + delay));
                if !running {
                    break;
                }
                if let HostEvent::Pad { slot, steam, guest } = event {
                    pads.borrow_mut().insert(slot, (steam, guest));
                }
                let _ = event_tx.send(event);
            }
            if running {
                serve(None);
            }
            let _ = event_tx.send(HostEvent::Stopped);
        });
        ActiveLaunch {
            events,
            commands,
            plan,
            game_name,
        }
    }
}

/// Set by `--window-stream` for the whole run, on top of the setting.
static FORCE_WINDOW_STREAM: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Share only a non-Steam game's window in every session of this run.
pub fn force_window_stream(on: bool) {
    FORCE_WINDOW_STREAM.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// `window_stream` from the settings, or forced by the command line.
pub(crate) fn window_stream_wanted(setting: bool) -> bool {
    setting || FORCE_WINDOW_STREAM.load(std::sync::atomic::Ordering::Relaxed)
}

/// Start `target` and open a Remote Play Together session for it.
/// `bitrate_mbps` is the host bitrate per guest; 0 keeps Steam's setting.
/// `window_stream` is the experimental setting (see [`LaunchPlan::desktop_stream`]).
pub fn start_launch(
    target: &Path,
    args: &[String],
    inputs: GuestInputs,
    bitrate_mbps: u32,
    window_stream: bool,
) -> Result<ActiveLaunch> {
    let window_stream = window_stream_wanted(window_stream);
    let target = clean_target_path(target);
    if !target.exists() {
        log(&format!(
            "Error: target executable does not exist: {:?}",
            target
        ));
        anyhow::bail!(
            "{}: {}",
            tr(
                "The game executable does not exist",
                "Plik wykonywalny gry nie istnieje"
            ),
            target.display()
        );
    }
    if crate::steam::active_user() == 0 {
        anyhow::bail!(
            "{}",
            tr(
                "Steam is not running or you are not signed in. Start Steam and try again.",
                "Steam nie jest uruchomiony albo nie jesteś zalogowany. Uruchom Steam i spróbuj ponownie."
            )
        );
    }

    let plan = LaunchPlan::for_target(&target);
    let game_name = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Game")
        .to_string();
    log(&format!(
        "start_launch: {:?} args={:?} plan={:?} inputs={:?}",
        target, args, plan, inputs
    ));
    if plan == LaunchPlan::External && window_stream {
        log(
            "start_launch: experimental window stream: the desktop is not shared, Steam has to capture the game through its overlay",
        );
    }

    let (event_tx, events) = mpsc::channel();
    let (commands, command_rx) = mpsc::channel();
    let args = args.to_vec();
    std::thread::spawn(move || {
        if let Err(e) = run_launch(
            &target,
            &args,
            plan,
            HostSetup {
                inputs,
                bitrate_mbps,
                desktop_stream: plan.desktop_stream(window_stream),
            },
            &event_tx,
            &command_rx,
        ) {
            log(&format!("run_launch failed: {e:#}"));
            let _ = event_tx.send(HostEvent::Error(format!("{e:#}")));
        }
        let _ = event_tx.send(HostEvent::Stopped);
    });

    Ok(ActiveLaunch {
        events,
        commands,
        plan,
        game_name,
    })
}

enum Game {
    Steam {
        appid: u32,
        misses: u32,
    },
    Child {
        child: std::process::Child,
        started: Instant,
        detached: bool,
    },
}

impl Game {
    /// False once the game is gone and the session should end with it.
    fn alive(&mut self, events: &Sender<HostEvent>) -> bool {
        match self {
            // RunningAppID flickers while Steam swaps processes (launchers); require a few misses
            Game::Steam { appid, misses } => {
                *misses = if crate::steam::running_appid() == *appid {
                    0
                } else {
                    *misses + 1
                };
                *misses < 5
            }
            Game::Child { detached: true, .. } => true,
            Game::Child {
                child,
                started,
                detached,
            } => match child.try_wait() {
                Ok(None) => true,
                Ok(Some(exit)) if started.elapsed() < LAUNCHER_HANDOFF => {
                    log(&format!(
                        "Start process exited after {:?} ({exit}); treating it as a launcher",
                        started.elapsed()
                    ));
                    let _ = events.send(HostEvent::Status(
                        tr("The start process exited right away (a launcher). The session stays open until you end it.", "Proces startowy zakończył się od razu (launcher). Sesja trwa do ręcznego zakończenia.").into(),
                    ));
                    *detached = true;
                    true
                }
                _ => false,
            },
        }
    }
}

/// Sleep for `duration`; false if a Stop arrived (or the caller went away) meanwhile.
fn wait_unless_stopped(duration: Duration, commands: &Receiver<HostCommand>) -> bool {
    let end = Instant::now() + duration;
    while Instant::now() < end {
        match commands.try_recv() {
            Ok(HostCommand::Stop) | Err(TryRecvError::Disconnected) => return false,
            _ => std::thread::sleep(Duration::from_millis(100)),
        }
    }
    true
}

/// Command that starts `target` from its own folder (batch files go through cmd.exe).
pub fn command_for(target: &Path) -> std::process::Command {
    let ext = target
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut command = if ext == "bat" || ext == "cmd" {
        let mut cmd = std::process::Command::new("cmd.exe");
        cmd.arg("/c").arg(target);
        cmd
    } else {
        std::process::Command::new(target)
    };
    command.current_dir(target.parent().unwrap_or_else(|| Path::new(".")));
    command
}

/// Start a non-Steam game through the overlay launcher (see `overlay.rs`), which stays alive
/// exactly as long as the game does.
fn spawn_external(target: &Path, args: &[String]) -> Result<std::process::Child> {
    let exe = std::env::current_exe().context("current_exe")?;
    let mut command = std::process::Command::new(exe);
    command
        .arg("--overlay-launch")
        .arg(NON_STEAM_SESSION_APPID.to_string())
        .arg(target)
        .args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().with_context(|| {
        format!(
            "{}: {}",
            tr(
                "Could not start the process",
                "Nie udało się uruchomić procesu"
            ),
            target.display()
        )
    })
}

/// How the session host process is started.
struct HostSetup {
    inputs: GuestInputs,
    bitrate_mbps: u32,
    desktop_stream: bool,
}

fn run_launch(
    target: &Path,
    args: &[String],
    plan: LaunchPlan,
    host: HostSetup,
    events: &Sender<HostEvent>,
    commands: &Receiver<HostCommand>,
) -> Result<()> {
    let status = |msg: String| {
        log(&msg);
        let _ = events.send(HostEvent::Status(msg));
    };

    let mut game = match plan {
        LaunchPlan::SteamApp { appid } => {
            if crate::steam::running_appid() != appid {
                status(format!(
                    "{} (AppID {appid})...",
                    tr(
                        "Starting the game through Steam",
                        "Uruchamianie gry przez Steam"
                    )
                ));
                crate::steam::launch_steam_app(appid, args)?;
                let deadline = Instant::now() + STEAM_LAUNCH_TIMEOUT;
                while crate::steam::running_appid() != appid {
                    if Instant::now() > deadline {
                        anyhow::bail!(
                            "{} (AppID {appid}, {} s)",
                            tr(
                                "Steam did not start the game in time",
                                "Steam nie uruchomił gry na czas"
                            ),
                            STEAM_LAUNCH_TIMEOUT.as_secs()
                        );
                    }
                    if !wait_unless_stopped(Duration::from_millis(500), commands) {
                        return Ok(());
                    }
                }
            }
            Game::Steam { appid, misses: 0 }
        }
        LaunchPlan::External => {
            status(format!(
                "{} {}...",
                tr("Starting", "Uruchamianie"),
                target.display()
            ));
            let child = spawn_external(target, args)?;
            log(&format!("Child process spawned, PID: {}", child.id()));
            Game::Child {
                child,
                started: Instant::now(),
                detached: false,
            }
        }
    };

    status(
        tr(
            "Game started. Opening the Remote Play Together session...",
            "Gra uruchomiona. Otwieranie sesji Remote Play Together...",
        )
        .into(),
    );
    if !wait_unless_stopped(GAME_WARMUP, commands) {
        return Ok(());
    }

    // A window-only session hands the host the launcher, to check Steam captures the game.
    let launcher = match &game {
        Game::Child { child, .. } if !host.desktop_stream => Some(child.id()),
        _ => None,
    };
    let mut session = Session::start(
        plan.session_appid(),
        host.desktop_stream,
        launcher,
        host.inputs,
        host.bitrate_mbps,
    )?;
    loop {
        loop {
            match session.events.try_recv() {
                Ok(HostEvent::Stopped) => {}
                Ok(ev) => {
                    let _ = events.send(ev);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    log("Session host exited");
                    return Ok(());
                }
            }
        }
        loop {
            match commands.try_recv() {
                Ok(HostCommand::Stop) | Err(TryRecvError::Disconnected) => {
                    session.stop();
                    return Ok(());
                }
                Ok(cmd) => session.send(cmd),
                Err(TryRecvError::Empty) => break,
            }
        }
        if !game.alive(events) {
            status(
                tr(
                    "Game closed. Ending the session...",
                    "Gra zakończona. Zamykanie sesji...",
                )
                .into(),
            );
            session.stop();
            return Ok(());
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, bytes: usize) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rpf-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("launch.log");
        std::fs::write(&path, vec![b'x'; bytes]).unwrap();
        path
    }

    #[test]
    fn tests_never_write_the_users_log() {
        let path = get_log_path();
        assert!(path.starts_with(std::env::temp_dir().join("rpf-test")));
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            assert!(!path.starts_with(PathBuf::from(local).join("RemotePlayForever")));
        }
    }

    #[test]
    fn small_log_is_left_alone() {
        let path = temp_file("small", 10);
        assert!(!rotate_log(&path, 100));
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn large_log_is_rotated_and_replaces_the_old_copy() {
        let path = temp_file("large", 200);
        let old = path.with_extension("log.old");
        std::fs::write(&old, b"older").unwrap();
        assert!(rotate_log(&path, 100));
        assert!(!path.exists());
        assert_eq!(std::fs::metadata(&old).unwrap().len(), 200);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    fn link(n: u32) -> String {
        format!("link-{n}")
    }

    /// Events until the launch is over, waiting for each one.
    fn drain(launch: &ActiveLaunch) -> Vec<HostEvent> {
        std::iter::from_fn(|| launch.wait_event()).collect()
    }

    #[test]
    fn scripted_launch_swaps_the_pads_it_announced() {
        let pad = |slot, guest| HostEvent::Pad {
            slot,
            steam: 0,
            guest,
        };
        let launch = ActiveLaunch::scripted(
            LaunchPlan::External,
            "Game".into(),
            vec![(Duration::ZERO, pad(0, 1)), (Duration::ZERO, pad(1, 2))],
            link,
        );
        assert_eq!(launch.wait_event(), Some(pad(0, 1)));
        assert_eq!(launch.wait_event(), Some(pad(1, 2)));
        launch.send(HostCommand::SwapPads(0, 1));
        assert_eq!(launch.wait_event(), Some(pad(1, 1)));
        assert_eq!(launch.wait_event(), Some(pad(0, 2)));
        // A free slot takes the controller and the slot it left is reported empty.
        launch.send(HostCommand::SwapPads(0, 3));
        assert_eq!(launch.wait_event(), Some(pad(3, 2)));
        assert_eq!(launch.wait_event(), Some(pad(0, 0)));
        launch.send(HostCommand::Stop);
        assert!(matches!(drain(&launch)[..], [HostEvent::Stopped]));
    }

    #[test]
    fn scripted_launch_plays_its_events_and_answers_links_and_invites() {
        let ms = Duration::from_millis;
        let launch = ActiveLaunch::scripted(
            LaunchPlan::External,
            "Game".into(),
            vec![
                (ms(0), HostEvent::Ready),
                (ms(5), HostEvent::GuestConnected),
            ],
            link,
        );
        assert!(matches!(launch.wait_event(), Some(HostEvent::Ready)));
        assert!(matches!(
            launch.wait_event(),
            Some(HostEvent::GuestConnected)
        ));
        launch.send(HostCommand::AddLink);
        assert!(matches!(launch.wait_event(), Some(HostEvent::Link(l)) if l == "link-1"));
        launch.send(HostCommand::Invite(42));
        assert_eq!(launch.wait_event(), Some(HostEvent::Invited(42)));
        launch.send(HostCommand::Stop);
        assert!(matches!(drain(&launch)[..], [HostEvent::Stopped]));
    }

    #[test]
    fn stopping_a_scripted_launch_skips_the_rest_of_the_script() {
        let launch = ActiveLaunch::scripted(
            LaunchPlan::SteamApp { appid: 1 },
            "Game".into(),
            vec![(Duration::from_secs(60), HostEvent::Ready)],
            link,
        );
        launch.send(HostCommand::Stop);
        assert!(matches!(drain(&launch)[..], [HostEvent::Stopped]));
        assert!(launch.poll().1);
    }

    #[test]
    fn missing_log_does_not_rotate() {
        assert!(!rotate_log(Path::new("definitely/not/here.log"), 1));
    }

    #[test]
    fn clean_target_path_strips_quotes_and_separators() {
        let expect = PathBuf::from(r"C:\Gry\Gra\gra.exe");
        assert_eq!(
            clean_target_path(Path::new(r#""C:\Gry\Gra\gra.exe""#)),
            expect
        );
        assert_eq!(
            clean_target_path(Path::new(r" C:\Gry\Gra\gra.exe\ ")),
            expect
        );
        assert_eq!(
            clean_target_path(Path::new(r"'C:\Gry\Gra\gra.exe'")),
            expect
        );
        assert_eq!(clean_target_path(Path::new(r"C:\Gry\Gra\gra.exe")), expect);
    }

    #[test]
    fn batch_files_run_through_cmd_from_their_own_folder() {
        let bat = command_for(Path::new(r"C:\Gry\Gra\start.bat"));
        assert_eq!(bat.get_program(), "cmd.exe");
        assert_eq!(bat.get_current_dir(), Some(Path::new(r"C:\Gry\Gra")));

        let exe = command_for(Path::new(r"C:\Gry\Gra\gra.exe"));
        assert_eq!(exe.get_program(), r"C:\Gry\Gra\gra.exe");
        assert_eq!(exe.get_args().count(), 0);
    }

    #[test]
    fn plan_for_non_steam_path_streams_desktop_under_fallback_appid() {
        let plan = LaunchPlan::for_target(Path::new(r"C:\Windows\System32\notepad.exe"));
        assert_eq!(plan, LaunchPlan::External);
        assert_eq!(plan.session_appid(), NON_STEAM_SESSION_APPID);
        assert!(plan.desktop_stream(false));
        assert!(!plan.desktop_stream(true), "experimental window stream");
    }

    #[test]
    fn the_command_line_flag_forces_the_window_stream_on_top_of_the_setting() {
        assert!(window_stream_wanted(true));
        assert!(!window_stream_wanted(false));
        force_window_stream(true);
        assert!(window_stream_wanted(false));
        force_window_stream(false);
    }

    #[test]
    fn plan_for_steam_app_uses_its_own_appid_and_game_capture() {
        let plan = LaunchPlan::SteamApp { appid: 312530 };
        assert_eq!(plan.session_appid(), 312530);
        assert!(!plan.desktop_stream(false));
        assert!(!plan.desktop_stream(true));
    }
}
