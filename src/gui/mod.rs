//! The window: a sidebar, the library with its launch panel, the guide, settings, and the session dock.

mod demo;
mod guide;
mod icons;
mod library;
mod nav;
mod session;
mod settings;
mod theme;

pub use guide::guide_steps;

use crate::config::Config;
use crate::i18n::tr;
use crate::runner::{LaunchPlan, start_launch};
use crate::steam::{Friend, SteamApp, SteamInstallation};
use crate::update::UpdateInfo;
use gpui_kit::assets::IconName;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use library::{Entry, Filter};
use session::{ActiveSession, SessionView};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// How often a running session's events are read.
const SESSION_POLL: Duration = Duration::from_millis(250);
/// How often the gamepad is read while the window is in front.
const PAD_POLL: Duration = Duration::from_millis(50);
/// The Steam status is re-read every this many session polls (2 s).
const STEAM_STATUS_TICKS: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Library,
    Guide,
    Settings,
}

/// Seconds since 1970 (UTC).
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The Win32 handle of `window`, as an integer so the shell stays `Send`-agnostic.
fn window_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// Installed Steam games and the Steam folder; empty when Steam is not installed.
fn load_steam() -> (Vec<SteamApp>, Option<PathBuf>) {
    let steam = SteamInstallation::detect().ok();
    let apps = steam
        .as_ref()
        .map(|s| s.get_installed_apps())
        .unwrap_or_default();
    (apps, steam.map(|s| s.steam_path))
}

/// A game's cover, in order: the picture the user picked here, the custom artwork set in Steam
/// (for a non-Steam game, through its Steam shortcut), Steam's cached library art.
/// Art found for one game without the user's help: Steam's cover, else the exe's icon.
#[derive(Clone, Debug, Default, PartialEq)]
struct FoundArt {
    cover: Option<PathBuf>,
    icon: Option<PathBuf>,
}

/// What the library reads from Steam's files and the games' executables. Kept until
/// [`Shell::load_library_disk`] runs again, so pinning, sorting or a cover pick only re-sort
/// in memory instead of parsing `localconfig.vdf` on the UI thread.
#[derive(Default)]
struct LibraryDisk {
    users: Vec<PathBuf>,
    shortcuts: Vec<crate::steam_art::Shortcut>,
    playtimes: std::collections::HashMap<u32, u64>,
    art: std::collections::HashMap<PathBuf, FoundArt>,
    preview: Option<(PathBuf, LaunchPlan)>,
}

impl LibraryDisk {
    /// Animation frames must not walk steamapps and reread every manifest.
    /// Keep a single preview until the selection or library changes. The
    /// launcher independently resolves the target again when starting.
    fn preview(&mut self, path: &Path, detect: impl FnOnce(&Path) -> LaunchPlan) -> LaunchPlan {
        if let Some((cached, plan)) = &self.preview
            && cached == path
        {
            return *plan;
        }
        let plan = detect(path);
        self.preview = Some((path.to_owned(), plan));
        plan
    }

    /// The art of `path`, found with `find` the first time it is asked for.
    fn art(&mut self, path: &Path, find: impl FnOnce(&Self) -> FoundArt) -> FoundArt {
        if let Some(art) = self.art.get(path) {
            return art.clone();
        }
        let art = find(self);
        self.art.insert(path.to_path_buf(), art.clone());
        art
    }
}

/// The picture the user picked for the game at `path`, while the file is still there.
fn picked_cover(config: &Config, path: &Path) -> Option<PathBuf> {
    config
        .game(path)
        .and_then(|g| g.cover.clone())
        .filter(|p| p.is_file())
}

/// Steam's own cover of a game: custom grid art, then the library cache.
fn found_cover(
    entry: &Entry,
    steam_path: Option<&Path>,
    users: &[PathBuf],
    shortcuts: &[crate::steam_art::Shortcut],
) -> Option<PathBuf> {
    match entry.source {
        library::Source::Steam { appid } => crate::steam_art::grid_cover(users, appid)
            .or_else(|| steam_path.and_then(|s| crate::steam::library_cover(s, appid))),
        library::Source::Custom => crate::steam_art::shortcut_appid(shortcuts, &entry.path)
            .and_then(|appid| crate::steam_art::grid_cover(users, appid)),
    }
}

/// Whether a game file is there: on disk, or in the demo library when `demo` is set.
fn game_exists(demo: Option<&[PathBuf]>, path: &Path) -> bool {
    demo.is_some_and(|known| known.iter().any(|k| library::same_path(k, path))) || path.is_file()
}

/// First dropped file that is a Windows executable.
fn dropped_executable(paths: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    paths
        .into_iter()
        .find(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")))
}

/// Open the window; `autostart` is a game to launch right away (`--run`, shortcuts, drag & drop).
/// `demo` fills the library with made-up games and plays back sessions instead of starting them.
pub fn run(autostart: Option<(PathBuf, Vec<String>)>, demo: bool) -> anyhow::Result<()> {
    let failure: Rc<RefCell<Option<anyhow::Error>>> = Rc::default();
    let failure_slot = failure.clone();
    gpui_kit::application()
        .with_assets(icons::AppAssets)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            theme::sync_motion(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1120.), px(740.)),
                    cx,
                ))),
                window_min_size: Some(size(px(900.), px(560.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("RemotePlayForever".into()),
                    ..Default::default()
                }),
                app_id: Some("RemotePlayForever".into()),
                ..Default::default()
            };
            if let Err(e) = gpui_kit::open_window(options, cx, |window, cx| {
                theme::install(window, cx);
                cx.new(|cx| Shell::new(autostart, demo, window, cx))
            }) {
                *failure_slot.borrow_mut() = Some(e);
                cx.quit();
            }
        });
    match failure.take() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

pub struct Shell {
    config: Config,
    steam_found: bool,
    steam_apps: Vec<SteamApp>,
    /// Steam's folder, for cover art from its library cache.
    steam_path: Option<PathBuf>,
    /// Steam friends of the signed-in account, offered for invites during a session.
    friends: Vec<Friend>,
    entries: Vec<Entry>,
    page: Page,
    filter: Filter,
    hovered_card: Option<usize>,
    details_open: bool,
    path_input: Entity<InputState>,
    args_input: Entity<InputState>,
    search_input: Entity<InputState>,
    friend_search: Entity<InputState>,
    bitrate_input: Entity<InputState>,
    /// Bitrate of the selected game; empty follows the global setting.
    game_bitrate_input: Entity<InputState>,
    /// The game `game_bitrate_input` currently shows.
    game_bitrate_path: Option<PathBuf>,
    motion_ip_input: Entity<InputState>,
    motion_port_input: Entity<InputState>,
    /// A message under the page header: (text, is_error).
    notice: Option<(String, bool)>,
    /// The main window's HWND, for hiding it to the tray.
    hwnd: Option<isize>,
    /// Tray icon and hotkey while a session runs.
    tray: Option<crate::tray::Tray>,
    /// Steam files and icons behind the library entries.
    disk: LibraryDisk,
    /// Setting up the tray was tried for the current session (it may have failed).
    tray_tried: bool,
    /// The window is hidden to the tray.
    hidden: bool,
    /// A file picker is open; another click must not open a second one.
    picking: bool,
    /// Focused when no field is: arrow keys, Enter and Esc then move through the library.
    focus: FocusHandle,
    /// The library's scroll area; its children are the cards or rows.
    library_scroll: ScrollHandle,
    session: Option<ActiveSession>,
    controller_tip_open: bool,
    steam_running: bool,
    update_rx: Option<Receiver<UpdateInfo>>,
    update: Option<UpdateInfo>,
    /// `--demo`: the made-up executables, which count as present; nothing is saved or started.
    demo: Option<Vec<PathBuf>>,
    _subscriptions: Vec<Subscription>,
    _poll: Task<()>,
    _pad: Task<()>,
}

impl Shell {
    fn new(
        autostart: Option<(PathBuf, Vec<String>)>,
        demo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let config = Config::load();
        let (config, steam_found, steam_apps, steam_path, demo) = if demo {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let (config, steam) = demo::config(config, now);
            (config, true, steam, None, Some(demo::paths()))
        } else {
            let (apps, path) = load_steam();
            (config, path.is_some(), apps, path, None)
        };
        let update_rx =
            (config.check_for_updates && demo.is_none()).then(crate::update::check_in_background);

        let initial_path = autostart
            .as_ref()
            .map(|(path, _)| path.display().to_string())
            .or_else(|| {
                config
                    .recent_games
                    .iter()
                    .find(|g| game_exists(demo.as_deref(), &g.path))
                    .map(|g| g.path.display().to_string())
            })
            .unwrap_or_default();
        let initial_args = autostart
            .as_ref()
            .map(|(_, args)| args.join(" "))
            .unwrap_or_default();

        let path_input = cx.new(|cx| InputState::new(window, cx).default_value(initial_path));
        let args_input = cx.new(|cx| InputState::new(window, cx).default_value(initial_args));
        let search_input = cx.new(|cx| InputState::new(window, cx));
        let friend_search = cx.new(|cx| InputState::new(window, cx));
        let friends = if demo.is_some() {
            demo::friends()
        } else {
            crate::steam::friends()
        };
        let bitrate = config.stream_bitrate_mbps.to_string();
        let bitrate_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(bitrate)
                .validate(|text, _| settings::digits_only(text))
                .step(1.)
        });
        let game_bitrate_input = cx.new(|cx| {
            InputState::new(window, cx)
                .validate(|text, _| settings::digits_only(text))
                .step(1.)
        });
        let motion_ip = config.motion_ip.clone();
        let motion_ip_input = cx.new(|cx| InputState::new(window, cx).default_value(motion_ip));
        let port = config.motion_port.to_string();
        let motion_port_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(port)
                .validate(|text, _| settings::digits_only(text) && text.len() <= 5)
        });

        let subscriptions =
            vec![
                cx.subscribe_in(&path_input, window, |this, _, event: &InputEvent, _, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => this.launch_from_inputs(cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                }),
                cx.subscribe_in(&args_input, window, |this, _, event: &InputEvent, _, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => this.launch_from_inputs(cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                }),
                cx.subscribe_in(&search_input, window, |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
                cx.subscribe_in(&friend_search, window, |_, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }),
                cx.subscribe_in(
                    &bitrate_input,
                    window,
                    |this, state, event: &InputEvent, window, cx| {
                        if !matches!(event, InputEvent::Change | InputEvent::Blur) {
                            return;
                        }
                        let text = state.read(cx).value().to_string();
                        let Some(mbps) = settings::parse_bitrate(&text) else {
                            return;
                        };
                        if mbps.to_string() != text.trim()
                            && (matches!(event, InputEvent::Blur) || !text.trim().is_empty())
                        {
                            state.update(cx, |s, cx| s.set_value(mbps.to_string(), window, cx));
                        }
                        if this.config.stream_bitrate_mbps != mbps {
                            this.config.stream_bitrate_mbps = mbps;
                            this.save_config();
                        }
                    },
                ),
                cx.subscribe_in(
                    &game_bitrate_input,
                    window,
                    |this, state, event: &InputEvent, _, cx| {
                        if !matches!(event, InputEvent::Change | InputEvent::Blur) {
                            return;
                        }
                        let Some(path) = this.game_bitrate_path.clone() else {
                            return;
                        };
                        let text = state.read(cx).value().to_string();
                        let Some(mbps) = settings::parse_game_bitrate(&text) else {
                            return;
                        };
                        if this.config.game(&path).and_then(|g| g.bitrate_mbps) != mbps {
                            this.config.edit_game(&path, |g| g.bitrate_mbps = mbps);
                            this.save_config();
                            cx.notify();
                        }
                    },
                ),
                cx.subscribe_in(
                    &motion_ip_input,
                    window,
                    |this, state, event: &InputEvent, _, cx| {
                        if matches!(event, InputEvent::Change) {
                            this.config.motion_ip = state.read(cx).value().trim().to_string();
                            this.save_config();
                            cx.notify();
                        }
                    },
                ),
                cx.subscribe_in(
                    &motion_port_input,
                    window,
                    |this, state, event: &InputEvent, _, cx| {
                        if matches!(event, InputEvent::Change) {
                            // An invalid port is stored as 0 so the endpoint check flags it.
                            this.config.motion_port =
                                settings::parse_port(&state.read(cx).value()).unwrap_or(0);
                            this.save_config();
                            cx.notify();
                        }
                    },
                ),
            ];

        let poll = cx.spawn(async move |this, cx| {
            let mut tick: u32 = 0;
            loop {
                cx.background_executor().timer(SESSION_POLL).await;
                tick = tick.wrapping_add(1);
                let alive = this.update(cx, |this, cx| this.tick(tick, cx));
                if alive.is_err() {
                    break;
                }
            }
        });

        let pad = cx.spawn_in(window, async move |this, cx| {
            let mut pad = nav::PadNav::default();
            let mut reader = nav::PadReader::default();
            let started = std::time::Instant::now();
            loop {
                cx.background_executor().timer(PAD_POLL).await;
                let alive = this.update_in(cx, |this, window, cx| {
                    let now = started.elapsed().as_millis() as u64;
                    let field_focused = window.focused(cx).is_some_and(|f| f != this.focus);
                    let listens = nav::pad_listens(
                        window.is_window_active(),
                        this.session_active(),
                        field_focused,
                    );
                    let input = if listens { reader.read(now) } else { None };
                    if let Some(input) = pad.update(input, now) {
                        this.navigate(input, window, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        let mut shell = Self {
            config,
            steam_found,
            steam_apps,
            steam_path,
            friends,
            entries: Vec::new(),
            page: Page::Library,
            filter: Filter::All,
            hovered_card: None,
            details_open: false,
            path_input,
            args_input,
            search_input,
            friend_search,
            bitrate_input,
            game_bitrate_input,
            game_bitrate_path: None,
            motion_ip_input,
            motion_port_input,
            notice: None,
            hwnd: window_hwnd(window),
            tray: None,
            disk: LibraryDisk::default(),
            tray_tried: false,
            hidden: false,
            picking: false,
            focus: cx.focus_handle(),
            library_scroll: ScrollHandle::new(),
            session: None,
            controller_tip_open: false,
            steam_running: demo.is_some() || crate::steam::active_user() != 0,
            update_rx,
            update: None,
            demo,
            _subscriptions: subscriptions,
            _poll: poll,
            _pad: pad,
        };
        shell.load_library_disk();
        shell.refresh_entries();
        shell.refresh_placeholders(window, cx);
        window.focus(&shell.focus, cx);
        if autostart.is_some() {
            shell.launch_from_inputs(cx);
        }
        shell
    }

    /// Session events, the Steam status and the update lookup, read on a timer.
    fn tick(&mut self, tick: u32, cx: &mut Context<Self>) {
        let mut changed = self.poll_session(cx);
        changed |= self.sync_tray(cx);
        if self.demo.is_none() && tick.is_multiple_of(STEAM_STATUS_TICKS) {
            let running = crate::steam::active_user() != 0;
            changed |= running != self.steam_running;
            self.steam_running = running;
        }
        if let Some(rx) = &self.update_rx
            && let Ok(info) = rx.try_recv()
        {
            self.update = Some(info);
            self.update_rx = None;
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn poll_session(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        if session.view.finished {
            return false;
        }
        let (events, finished) = session.launch.poll();
        let changed = !events.is_empty() || finished;
        for event in events {
            match &event {
                crate::session::HostEvent::Friends(list) => {
                    self.friends =
                        crate::steam::friends_from_host(list.clone(), self.steam_path.as_deref());
                    continue;
                }
                crate::session::HostEvent::Ready => {
                    session.live_since.get_or_insert_with(unix_now);
                    for steam in std::mem::take(&mut session.pending_invites) {
                        session
                            .launch
                            .send(crate::session::HostCommand::Invite(steam));
                    }
                }
                crate::session::HostEvent::Player { steam, name, .. } => {
                    let name = self
                        .friends
                        .iter()
                        .find(|f| *steam != 0 && f.steam == *steam)
                        .map_or_else(|| name.clone(), |f| f.name.clone());
                    let known = session.players.iter().any(|p| {
                        if *steam != 0 {
                            p.steam == *steam
                        } else {
                            p.name == name
                        }
                    });
                    if !known {
                        session.players.push(crate::config::SessionGuest {
                            steam: *steam,
                            name,
                        });
                    }
                }
                _ => {}
            }
            let is_link = matches!(event, crate::session::HostEvent::Link(_));
            let copy = self.config.copy_link_automatically || session.copy_next_link;
            if let Some(link) = session.view.apply(event, copy) {
                cx.write_to_clipboard(ClipboardItem::new_string(link));
                if session.copy_next_link
                    && let Some(tray) = &self.tray
                {
                    tray.notify(
                        tr("Guest link copied", "Link dla gościa skopiowany"),
                        tr(
                            "Paste it to the next friend who should join.",
                            "Wklej go kolejnemu znajomemu, który ma dołączyć.",
                        ),
                    );
                }
            }
            if is_link {
                session.copy_next_link = false;
            }
        }
        session.view.finished = finished;
        if finished && let Some(live_since) = session.live_since {
            let record = crate::config::SessionRecord {
                path: session.path.clone(),
                name: session.launch.game_name.clone(),
                started: live_since,
                minutes: (unix_now().saturating_sub(live_since) + 30) / 60,
                guests: session.players.clone(),
            };
            self.config.record_session(record);
            self.save_config();
            // Steam has new play time for its own games now.
            self.load_library_disk();
            self.refresh_entries();
        }
        changed
    }

    /// The tray icon and hotkey live exactly as long as a running session; their clicks and
    /// presses are handled here. True when something on screen changed.
    fn sync_tray(&mut self, cx: &mut Context<Self>) -> bool {
        let active = self.session_active();
        if !active {
            self.tray_tried = false;
            if self.tray.take().is_some() && self.hidden {
                self.set_hidden(false);
            }
            return false;
        }
        if !self.tray_tried {
            self.tray_tried = true;
            let game = self
                .session
                .as_ref()
                .map_or("", |s| s.launch.game_name.as_str());
            self.tray = crate::tray::Tray::new(&format!("RemotePlayForever: {game}"));
            match &self.tray {
                None => crate::runner::log("Could not add the tray icon."),
                Some(t) if !t.has_hotkey() => crate::runner::log(&format!(
                    "{} is taken by another program; no hotkey this session.",
                    crate::tray::HOTKEY_LABEL
                )),
                Some(_) => {}
            }
            if self.config.hide_during_session && self.tray.is_some() {
                self.set_hidden(true);
            }
        }
        let events = self.tray.as_ref().map(|t| t.events()).unwrap_or_default();
        let changed = !events.is_empty();
        for event in events {
            match event {
                crate::tray::TrayEvent::Show => self.set_hidden(false),
                crate::tray::TrayEvent::NewLink => self.request_link(cx),
            }
        }
        changed
    }

    /// Ask the session host for one more guest link and copy it when it comes.
    fn request_link(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.session.as_mut().filter(|s| !s.view.finished) {
            s.launch.send(crate::session::HostCommand::AddLink);
            s.copy_next_link = true;
            s.view.status = tr(
                "Creating a link for another guest...",
                "Tworzenie linku dla kolejnego gościa...",
            )
            .into();
            cx.notify();
        }
    }

    /// Hide the window to the tray, or bring it back. Hiding needs the tray icon to return by.
    fn set_hidden(&mut self, hidden: bool) {
        let Some(hwnd) = self.hwnd else {
            return;
        };
        if hidden && self.tray.is_none() {
            return;
        }
        crate::tray::set_window_visible(hwnd, !hidden);
        self.hidden = hidden;
    }

    fn session_active(&self) -> bool {
        self.session.as_ref().is_some_and(|s| !s.view.finished)
    }

    fn save_config(&mut self) {
        crate::i18n::set_language(self.config.language);
        if let Err(e) = self.config.save() {
            crate::runner::log(&format!("Saving settings failed: {e:#}"));
        }
    }

    /// Read Steam's user folders, shortcuts and play times, and forget the art found so far.
    fn load_library_disk(&mut self) {
        let users = self.steam_path.as_deref().map_or_else(Vec::new, |steam| {
            crate::steam_art::user_dirs(steam, crate::steam::active_user())
        });
        self.disk = LibraryDisk {
            shortcuts: crate::steam_art::shortcuts(&users),
            playtimes: crate::steam::playtimes(&users),
            users,
            ..Default::default()
        };
    }

    /// Rebuild the library list from the config and what [`Shell::load_library_disk`] read.
    fn refresh_entries(&mut self) {
        let demo = self.demo.as_deref();
        self.entries = library::build_entries(&self.config.recent_games, &self.steam_apps, |p| {
            game_exists(demo, p)
        });
        let icons = Config::config_path().parent().map(|dir| dir.join("icons"));
        let steam_path = self.steam_path.as_deref();
        for entry in &mut self.entries {
            entry.favorite = self.config.game(&entry.path).is_some_and(|g| g.favorite);
            // Steam counts its own games (sessions included); others count our sessions.
            entry.play_minutes = match entry.source {
                library::Source::Steam { appid } => {
                    self.disk.playtimes.get(&appid).copied().unwrap_or(0)
                }
                _ => self.config.session_minutes(&entry.path),
            };
            let found = self.disk.art(&entry.path, |disk| {
                let cover = found_cover(entry, steam_path, &disk.users, &disk.shortcuts);
                // Demo games have no files to take an icon from.
                let icon = match (&cover, demo, icons.as_deref()) {
                    (None, None, Some(dir)) => crate::exe_icon::cached(&entry.path, dir),
                    _ => None,
                };
                FoundArt { cover, icon }
            });
            let picked = picked_cover(&self.config, &entry.path);
            entry.icon = if picked.is_none() { found.icon } else { None };
            entry.cover = picked.or(found.cover);
        }
        library::sort_entries(&mut self.entries, self.config.library_sort);
    }

    /// Launch the game at `path` and invite `friends` once the session is live.
    pub(super) fn play_again(&mut self, path: &Path, friends: Vec<u64>, cx: &mut Context<Self>) {
        let args = self.args_input.read(cx).value().to_string();
        self.launch(&path.display().to_string(), &args);
        if let Some(s) = self.session.as_mut().filter(|s| !s.view.finished) {
            s.pending_invites = friends;
        }
        cx.notify();
    }

    /// Read the Steam games, covers, icons and play times again, e.g. after installing a game.
    pub(super) fn reload_library(&mut self, cx: &mut Context<Self>) {
        let before = self.entries.len();
        if self.demo.is_none() {
            let (apps, path) = load_steam();
            self.steam_found = path.is_some();
            self.steam_apps = apps;
            self.steam_path = path;
            // During a session the session host keeps the friend list current.
            if !self.session_active() {
                self.friends = crate::steam::friends();
            }
        }
        self.load_library_disk();
        self.refresh_entries();
        let now = self.entries.len();
        self.notice = Some((
            match now.cmp(&before) {
                std::cmp::Ordering::Greater => format!(
                    "{} {}",
                    tr(
                        "Library refreshed. New games:",
                        "Biblioteka odświeżona. Nowe gry:"
                    ),
                    now - before
                ),
                _ => tr("Library refreshed.", "Biblioteka odświeżona.").to_string(),
            },
            false,
        ));
        cx.notify();
    }

    /// Pin the game at `path` to the top of the library, or unpin it.
    pub(super) fn toggle_favorite(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.config.edit_game(path, |g| g.favorite = !g.favorite);
        self.save_config();
        self.refresh_entries();
        cx.notify();
    }

    /// Let the user pick a picture as the cover of the game at `path`.
    pub(super) fn pick_cover(&mut self, path: &Path, window: &Window, cx: &mut Context<Self>) {
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter(
                tr("Images (*.png, *.jpg)", "Obrazy (*.png, *.jpg)"),
                &["png", "jpg", "jpeg"],
            )
            .set_title(tr("Pick a cover picture", "Wybierz obraz okładki"));
        let path = path.to_path_buf();
        self.pick_file(dialog, window, cx, move |this, picture, _, cx| {
            this.config.edit_game(&path, |g| g.cover = Some(picture));
            this.save_config();
            this.refresh_entries();
            cx.notify();
        });
    }

    /// Show a file picker without blocking the window and hand the picked file to `then`.
    ///
    /// A blocking picker runs Windows' modal message loop inside the click handler, while GPUI
    /// still holds the app borrowed for that handler. GPUI's own tasks then run from that loop
    /// and borrow the app again, which panics ("RefCell already borrowed"). rfd's async picker
    /// runs the dialog on its own thread, and the result arrives in a task of ours.
    fn pick_file(
        &mut self,
        dialog: rfd::AsyncFileDialog,
        window: &Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.picking {
            return;
        }
        self.picking = true;
        cx.spawn_in(window, async move |this, cx| {
            let picked = dialog.pick_file().await.map(|f| f.path().to_path_buf());
            let _ = this.update_in(cx, |this, window, cx| {
                this.picking = false;
                if let Some(path) = picked {
                    then(this, path, window, cx);
                }
            });
        })
        .detach();
    }

    /// Go back to the cover found automatically.
    pub(super) fn reset_cover(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.config.edit_game(path, |g| g.cover = None);
        self.save_config();
        self.refresh_entries();
        cx.notify();
    }

    fn game_exists(&self, path: &Path) -> bool {
        game_exists(self.demo.as_deref(), path)
    }

    /// How `path` would be launched. Demo games have no files to look at, so their library entry decides.
    fn plan_for(&mut self, path: &Path) -> LaunchPlan {
        if self.demo.is_none() {
            return self.disk.preview(path, LaunchPlan::for_target);
        }
        match self
            .entries
            .iter()
            .find(|e| library::same_path(&e.path, path))
        {
            Some(Entry {
                source: library::Source::Steam { appid },
                ..
            }) => LaunchPlan::SteamApp { appid: *appid },
            _ => LaunchPlan::External,
        }
    }

    /// Placeholders are plain strings, so they are reset when the language changes.
    fn refresh_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let texts = [
            (
                &self.path_input,
                tr("Path to the game's .exe", "Ścieżka do pliku .exe gry"),
            ),
            (
                &self.args_input,
                tr("optional, e.g. -fullscreen", "opcjonalnie, np. -fullscreen"),
            ),
            (&self.search_input, tr("Search games...", "Szukaj gry...")),
            (
                &self.friend_search,
                tr("Search friends...", "Szukaj znajomych..."),
            ),
            (&self.motion_ip_input, "127.0.0.1"),
            (&self.motion_port_input, "26760"),
        ];
        for (input, text) in texts {
            input.update(cx, |s, cx| s.set_placeholder(text, window, cx));
        }
    }

    /// The cleaned path in the launch panel, when it is not empty.
    fn selected_path(&self, cx: &App) -> Option<PathBuf> {
        let text = self.path_input.read(cx).value();
        (!text.trim().is_empty())
            .then(|| crate::runner::clean_target_path(Path::new(text.as_ref())))
    }

    fn select_game(
        &mut self,
        path: &Path,
        args: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = path.display().to_string();
        self.path_input
            .update(cx, |s, cx| s.set_value(path, window, cx));
        let args = args.to_string();
        self.args_input
            .update(cx, |s, cx| s.set_value(args, window, cx));
        self.notice = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Keys of the whole window. Arrows, Enter and Esc act only when no field has focus.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if mods.control && !mods.alt && key == "f" {
            self.page = Page::Library;
            let search = self.search_input.read(cx).focus_handle(cx);
            window.focus(&search, cx);
        } else if mods.modified() {
            return;
        } else if key == "f5" {
            self.reload_library(cx);
        } else if !self.focus.is_focused(window) {
            if key == "escape" {
                window.focus(&self.focus, cx);
            }
            return;
        } else {
            let input = match key {
                "enter" => nav::PadInput::Confirm,
                "escape" => nav::PadInput::Back,
                key => match nav::Dir::from_key(key) {
                    Some(dir) => nav::PadInput::Move(dir),
                    None => return,
                },
            };
            self.navigate(input, window, cx);
        }
        cx.stop_propagation();
    }

    /// One step of keyboard or pad navigation.
    fn navigate(&mut self, input: nav::PadInput, window: &mut Window, cx: &mut Context<Self>) {
        match input {
            nav::PadInput::Move(dir) if self.page == Page::Library => {
                self.move_selection(dir, window, cx);
            }
            nav::PadInput::Move(_) => {}
            nav::PadInput::Confirm => {
                let ready = self.page == Page::Library
                    && !self.session_active()
                    && self.selected_path(cx).is_some_and(|p| self.game_exists(&p));
                if ready {
                    self.launch_from_inputs(cx);
                }
            }
            nav::PadInput::Back if self.page != Page::Library => {
                self.page = Page::Library;
                window.focus(&self.focus, cx);
                cx.notify();
            }
            nav::PadInput::Back => {
                for input in [&self.path_input, &self.args_input] {
                    input.update(cx, |s, cx| s.set_value("", window, cx));
                }
                self.notice = None;
                cx.notify();
            }
        }
    }

    /// Put a picked or dropped executable in the library, select it and scroll to it. The
    /// filter and search are reset when they would hide it.
    fn add_to_library(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let added = self.config.add_game(path);
        if added {
            self.save_config();
            self.refresh_entries();
        }
        let shown_now = |this: &Self, query: &str| {
            library::visible(&this.entries, this.filter, query)
                .iter()
                .position(|e| library::same_path(&e.path, path))
        };
        let query = self.search_input.read(cx).value().to_string();
        if shown_now(self, &query).is_none() {
            self.filter = Filter::All;
            self.search_input
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.page = Page::Library;
        let args = self
            .entries
            .iter()
            .find(|e| library::same_path(&e.path, path))
            .map(|e| e.args.join(" "))
            .unwrap_or_default();
        self.select_game(path, &args, window, cx);
        if let Some(ix) = shown_now(self, "") {
            self.library_scroll.scroll_to_item(ix);
        }
        let name = self
            .entries
            .iter()
            .find(|e| library::same_path(&e.path, path))
            .map_or_else(|| path.display().to_string(), |e| e.name.clone());
        self.notice = Some((
            if added {
                format!(
                    "{}: {name}",
                    tr("Added to the library", "Dodano do biblioteki")
                )
            } else {
                format!(
                    "{}: {name}",
                    tr("Already in the library", "Już jest w bibliotece")
                )
            },
            false,
        ));
        cx.notify();
    }

    /// Select the game next to the selected one, as laid out on screen, and scroll to it.
    fn move_selection(&mut self, dir: nav::Dir, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.search_input.read(cx).value().to_string();
        let selected = self.selected_path(cx);
        let shown = library::visible(&self.entries, self.filter, &query);
        let current =
            selected.and_then(|p| shown.iter().position(|e| library::same_path(&e.path, &p)));
        let columns = match self.config.library_view {
            crate::config::LibraryView::Grid => nav::columns(
                (0..shown.len())
                    .map_while(|ix| self.library_scroll.bounds_for_item(ix))
                    .map(|b| f32::from(b.origin.y)),
            ),
            crate::config::LibraryView::List => 1,
        };
        let Some(ix) = nav::step(current, shown.len(), columns, dir) else {
            return;
        };
        let (path, args) = (shown[ix].path.clone(), shown[ix].args.join(" "));
        self.select_game(&path, &args, window, cx);
        self.library_scroll.scroll_to_item(ix);
    }

    fn browse(&mut self, window: &Window, cx: &mut Context<Self>) {
        let dialog = rfd::AsyncFileDialog::new()
            .add_filter(
                tr("Executables (*.exe)", "Pliki wykonywalne (*.exe)"),
                &["exe"],
            )
            .set_title(tr(
                "Pick the game executable (.exe)",
                "Wybierz plik wykonywalny gry (.exe)",
            ));
        self.pick_file(dialog, window, cx, |this, path, window, cx| {
            this.add_to_library(&path, window, cx);
        });
    }

    fn launch_from_inputs(&mut self, cx: &mut Context<Self>) {
        let path = self.path_input.read(cx).value().to_string();
        let args = self.args_input.read(cx).value().to_string();
        if !path.trim().is_empty() {
            self.launch(&path, &args);
        }
        cx.notify();
    }

    fn launch(&mut self, path_str: &str, args_str: &str) {
        if self.session_active() {
            self.notice = Some((
                tr(
                    "A session is already running. End it before launching another game.",
                    "Sesja już trwa. Zakończ ją, zanim uruchomisz kolejną grę.",
                )
                .into(),
                true,
            ));
            return;
        }

        let path = crate::runner::clean_target_path(Path::new(path_str));
        if !self.game_exists(&path) {
            self.notice = Some((
                format!(
                    "{}: {path_str}",
                    tr("File does not exist", "Plik nie istnieje")
                ),
                true,
            ));
            return;
        }

        let args: Vec<String> = args_str.split_whitespace().map(|s| s.to_string()).collect();
        self.config.add_recent(&path, &args);
        self.save_config();
        if self.demo.is_none() {
            self.friends = crate::steam::friends();
        }
        self.refresh_entries();
        let inputs = self.config.guest_inputs(&path);

        let started = if self.demo.is_some() {
            let name = self
                .entries
                .iter()
                .find(|e| library::same_path(&e.path, &path))
                .map_or_else(
                    || {
                        path.file_stem()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    },
                    |e| e.name.clone(),
                );
            Ok(demo::launch(self.plan_for(&path), name))
        } else {
            start_launch(
                &path,
                &args,
                inputs,
                self.config.bitrate_mbps(&path),
                self.config.window_stream,
            )
        };
        match started {
            Ok(launch) => {
                self.notice = None;
                self.controller_tip_open = false;
                self.session = Some(ActiveSession {
                    launch,
                    view: SessionView {
                        motion: self.config.forward_motion,
                        status: tr("Starting...", "Uruchamianie...").into(),
                        ..SessionView::default()
                    },
                    keyboard: inputs.keyboard,
                    mouse: inputs.mouse,
                    controller: inputs.controller,
                    copy_next_link: false,
                    path: path.clone(),
                    live_since: None,
                    players: Vec::new(),
                    pending_invites: Vec::new(),
                    pad_pick: None,
                    host_steam: if self.demo.is_some() {
                        demo::HOST_STEAM
                    } else {
                        match crate::steam::active_user() {
                            0 => 0,
                            account => crate::steam::STEAM_ID_BASE + u64::from(account),
                        }
                    },
                });
            }
            Err(e) => {
                self.notice = Some((
                    format!("{}: {e:#}", tr("Launch failed", "Błąd uruchamiania")),
                    true,
                ));
            }
        }
    }

    fn create_shortcut(&mut self, path: &Path) {
        if self.demo.is_some() {
            self.notice = Some((
                tr(
                    "Demo mode: no shortcut was created.",
                    "Tryb demo: skrót nie został utworzony.",
                )
                .into(),
                false,
            ));
            return;
        }
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Game");
        self.notice = Some(
            match crate::installer::create_desktop_shortcut(name, path) {
                Ok(p) => (
                    format!(
                        "{}: {}",
                        tr("Shortcut created", "Utworzono skrót"),
                        p.display()
                    ),
                    false,
                ),
                Err(e) => (format!("{e:#}"), true),
            },
        );
    }

    /// Dropping a game's .exe on the window adds it to the library and selects it.
    fn handle_drop(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        match dropped_executable(paths.paths().iter().cloned()) {
            Some(path) => self.add_to_library(&path, window, cx),
            None => {
                self.notice = Some((
                    tr(
                        "Only .exe files can be launched. Drop the game's executable.",
                        "Można uruchomić tylko pliki .exe. Upuść plik wykonywalny gry.",
                    )
                    .into(),
                    true,
                ));
                cx.notify();
            }
        }
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (dot, steam_text) = if !self.steam_found {
            (theme.danger, tr("Steam not found", "Nie wykryto Steam"))
        } else if self.steam_running {
            (theme.success, tr("Steam is running", "Steam działa"))
        } else {
            (
                theme.warning,
                tr("Steam is not running", "Steam nie działa"),
            )
        };

        let accent = theme.sidebar_accent;
        let item = |page: Page, filter: Option<Filter>, label: &'static str, icon: IconName| {
            let selected = self.page == page && filter.is_none_or(|f| f == self.filter);
            h_flex()
                .id(label)
                .w_full()
                .h(px(40.))
                .px_3()
                .gap_3()
                .cursor_pointer()
                .rounded(theme.radius)
                .text_sm()
                .text_color(theme.muted_foreground)
                .hover(|s| s.bg(theme.muted).text_color(theme.foreground))
                .when(selected, |s| s.font_semibold().text_color(theme.primary))
                .child(Icon::new(icon).with_size(px(17.)))
                .child(div().flex_1().child(label))
                .when_some(filter, |row, filter| {
                    row.child(mono(library::count(&self.entries, filter).to_string(), cx).text_xs())
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    if let Some(f) = filter {
                        this.filter = f;
                        this.library_scroll.set_offset(point(px(0.), px(0.)));
                    }
                    cx.notify();
                }))
                .with_spring(
                    label,
                    glide(if selected { 1. } else { 0. }),
                    move |row, t| row.bg(accent.opacity(t)).pl(px(12. + t * 3.)),
                )
        };

        v_flex()
            .flex_none()
            .w(px(196.))
            .h_full()
            .p_3()
            .gap_1()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                h_flex()
                    .gap_2()
                    .py_3()
                    .px_1()
                    // 189 x 93, the mark of the app icon (scripts/make_icon.py)
                    .child(img("forever.svg").w(px(46.)).h(px(22.6)))
                    .child(
                        v_flex()
                            .child(
                                div()
                                    .font_bold()
                                    .text_size(px(16.))
                                    .line_height(px(19.))
                                    .child("RemotePlay"),
                            )
                            .child(
                                div()
                                    .text_color(theme.muted_foreground)
                                    .font_medium()
                                    .text_sm()
                                    .child("Forever"),
                            ),
                    ),
            )
            .child(
                div()
                    .child(tr("Library", "Biblioteka"))
                    .font_medium()
                    .px_3()
                    .pt_5()
                    .pb_1()
                    .text_xs()
                    .text_color(theme.muted_foreground),
            )
            .children(Filter::ALL.map(|f| {
                item(
                    Page::Library,
                    Some(f),
                    f.label(),
                    match f {
                        Filter::All => IconName::Library,
                        Filter::Recent => IconName::AlarmClock,
                        Filter::Steam => IconName::Gamepad2,
                        Filter::Custom => IconName::FolderOpen,
                    },
                )
            }))
            .child(div().my_3().h(px(1.)).bg(theme.border))
            .child(item(
                Page::Guide,
                None,
                tr("Guide", "Poradnik"),
                IconName::BookOpen,
            ))
            .child(item(
                Page::Settings,
                None,
                tr("Settings", "Ustawienia"),
                IconName::Settings,
            ))
            .child(div().flex_1())
            .child(
                v_flex()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .text_xs()
                            .font_medium()
                            .child(
                                div()
                                    .p(px(4.))
                                    .rounded_full()
                                    .bg(dot.opacity(0.15))
                                    .child(div().size_2().rounded_full().bg(dot)),
                            )
                            .child(steam_text),
                    )
                    .when(self.steam_found && !self.steam_running, |this| {
                        this.child(
                            Button::new("start-steam")
                                .outline()
                                .xsmall()
                                .w_full()
                                .label(tr("Start Steam", "Uruchom Steam"))
                                .on_click(|_, _, _| {
                                    let _ = std::process::Command::new("explorer")
                                        .arg("steam://open/main")
                                        .spawn();
                                }),
                        )
                    }),
            )
            .child(
                h_flex()
                    .px_3()
                    .pt_1()
                    .gap_2()
                    .text_color(theme.muted_foreground)
                    .text_xs()
                    .child(mono(concat!("v", env!("CARGO_PKG_VERSION")), cx))
                    .when(self.demo.is_some(), |s| {
                        s.child(Tag::warning().small().outline().child("Demo"))
                    }),
            )
    }

    /// Update notice, Steam warning and the last action's message, above the page.
    fn render_banners(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut banners = Vec::new();
        if let Some(update) = self.update.clone() {
            let url = update.url.clone();
            let theme = cx.theme().clone();
            banners.push(
                h_flex()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .bg(theme.info.opacity(0.08))
                    .text_sm()
                    .child(Icon::new(IconName::Download).small().text_color(theme.info))
                    .child(div().flex_1().child(format!(
                        "{} {}",
                        tr("New version available:", "Dostępna nowa wersja:"),
                        update.version
                    )))
                    .child(
                        Button::new("download-update")
                            .primary()
                            .small()
                            .label(tr("Download", "Pobierz"))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .child(
                        Button::new("hide-update")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip(tr(
                                "Hide until the next start",
                                "Ukryj do następnego uruchomienia",
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.update = None;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        if self.steam_found && !self.steam_running {
            banners.push(
                Alert::warning(
                    "steam-off",
                    tr(
                        "Steam is not running. Remote Play Together needs it signed in.",
                        "Steam nie działa. Remote Play Together wymaga zalogowanego Steam.",
                    ),
                )
                .banner()
                .into_any_element(),
            );
        }
        if let Some((text, is_error)) = self.notice.clone() {
            let alert = if is_error {
                Alert::error("notice", text)
            } else {
                Alert::success("notice", text)
            };
            banners.push(
                alert
                    .banner()
                    .on_close(cx.listener(|this, _, _, cx| {
                        this.notice = None;
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        banners
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let page = match self.page {
            Page::Library => self.render_library(window, cx).into_any_element(),
            Page::Guide => self.render_guide(cx).into_any_element(),
            Page::Settings => self.render_settings(cx).into_any_element(),
        };
        let banners = self.render_banners(cx);
        let dock = self.render_session_dock(cx);

        h_flex()
            .id("shell")
            .group("shell")
            .relative()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.handle_drop(paths, window, cx);
            }))
            .child(self.render_sidebar(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .children(banners)
                    .child(div().flex_1().min_h_0().child(page))
                    .children(dock),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme.overlay)
                    .opacity(0.)
                    .group_drag_over::<ExternalPaths>("shell", |s| s.opacity(1.))
                    .child(
                        v_flex()
                            .items_center()
                            .gap_3()
                            .px_10()
                            .py_8()
                            .rounded(theme.radius_lg)
                            .border_2()
                            .border_dashed()
                            .border_color(theme.drag_border)
                            .bg(theme.background)
                            .child(
                                Icon::new(IconName::Download)
                                    .large()
                                    .text_color(theme.drag_border),
                            )
                            .child(
                                div().text_lg().font_semibold().child(tr(
                                    "Drop the game's .exe here",
                                    "Upuść tu plik .exe gry",
                                )),
                            ),
                    ),
            )
    }
}

/// Text in the theme's monospace font.
fn mono(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .font_family(cx.theme().mono_font_family.clone())
        .child(text.into())
}

/// Secondary text.
fn muted_text(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

fn page_title(title: &'static str, subtitle: &'static str, cx: &App) -> Div {
    v_flex()
        .flex_none()
        .gap_1()
        .child(reveal("page-title", heading(title), 0))
        .child(muted_text(subtitle, cx).text_sm())
}

fn heading(title: &'static str) -> Div {
    div()
        .font_family("Segoe UI Variable Display")
        .font_bold()
        .text_size(px(27.))
        .line_height(px(36.))
        .child(title)
}

// Relative offsets leave the scroll geometry and hit targets of adjacent rows intact.
// GPUI skips animation frames when the system requests reduced motion.
fn reveal(id: impl Into<ElementId>, element: Div, delay_ms: u64) -> impl IntoElement {
    let duration = 220 + delay_ms;
    element.relative().with_animation(
        id,
        Animation::new(Duration::from_millis(duration)),
        move |el, progress| {
            let remaining = ((1. - progress) * duration as f32 / 220.).min(1.).powi(3);
            el.top(px(7. * remaining)).opacity(1. - remaining)
        },
    )
}

fn glide(target: f32) -> SpringAnimation<f32> {
    SpringAnimation::new(SpringConfig::new(1024., 64., 1.)).to(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    // The window toolkit's glob export carries its own `test` macro; keep the standard one.
    use std::prelude::v1::test;

    #[test]
    fn the_window_never_opens_a_blocking_file_picker() {
        // A blocking picker crashed the app on Windows on Add game (see `Shell::pick_file`).
        let sources = [
            ("mod.rs", include_str!("mod.rs")),
            ("library.rs", include_str!("library.rs")),
            ("settings.rs", include_str!("settings.rs")),
            ("session.rs", include_str!("session.rs")),
            ("guide.rs", include_str!("guide.rs")),
            ("nav.rs", include_str!("nav.rs")),
            ("demo.rs", include_str!("demo.rs")),
        ];
        let blocking = ["rfd::", "FileDialog::new()"].concat();
        for (name, text) in sources {
            assert!(!text.contains(&blocking), "{name} opens a blocking picker");
        }
    }

    #[test]
    fn covers_come_from_the_pick_then_steam_artwork_then_the_library_cache() {
        let root = std::env::temp_dir().join(format!("rpf-gui-covers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let user = root.join("userdata").join("7");
        let grid = user.join("config").join("grid");
        let cache = root.join("appcache").join("librarycache");
        std::fs::create_dir_all(&grid).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        let write = |p: &Path| std::fs::write(p, b"x").unwrap();
        write(&cache.join("10_library_600x900.jpg"));
        write(&cache.join("20_library_600x900.jpg"));
        write(&grid.join("20p.png"));
        write(&grid.join("3000000000p.jpg"));
        let picked = root.join("mine.png");
        write(&picked);

        let entry = |path: &str, source| Entry {
            name: "g".into(),
            path: PathBuf::from(path),
            source,
            args: Vec::new(),
            last_played: None,
            cover: None,
            icon: None,
            favorite: false,
            play_minutes: 0,
        };
        let users = vec![user.clone()];
        let shortcuts = vec![crate::steam_art::Shortcut {
            appid: 3_000_000_000,
            exe: PathBuf::from(r"C:\Emu\emu.exe"),
        }];
        let mut config = Config::default();
        let cover = |e: &Entry, config: &Config| {
            picked_cover(config, &e.path)
                .or_else(|| found_cover(e, Some(&root), &users, &shortcuts))
        };

        let steam10 = entry(r"C:\S\ten.exe", library::Source::Steam { appid: 10 });
        let steam20 = entry(r"C:\S\twenty.exe", library::Source::Steam { appid: 20 });
        let emu = entry(r"c:\emu\EMU.exe", library::Source::Custom);
        let other = entry(r"C:\x.exe", library::Source::Custom);
        assert_eq!(
            cover(&steam10, &config),
            Some(cache.join("10_library_600x900.jpg"))
        );
        assert_eq!(cover(&steam20, &config), Some(grid.join("20p.png")));
        assert_eq!(cover(&emu, &config), Some(grid.join("3000000000p.jpg")));
        assert_eq!(cover(&other, &config), None);

        config.edit_game(&steam20.path, |g| g.cover = Some(picked.clone()));
        config.edit_game(&other.path, |g| g.cover = Some(root.join("gone.png")));
        assert_eq!(cover(&steam20, &config), Some(picked));
        // A picked picture that was deleted falls back to what is found.
        assert_eq!(cover(&other, &config), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn found_art_is_looked_up_once_per_game_until_the_disk_is_read_again() {
        let mut disk = LibraryDisk::default();
        let mut lookups = 0;
        let art = FoundArt {
            cover: Some(PathBuf::from("c.png")),
            icon: None,
        };
        for _ in 0..3 {
            let got = disk.art(Path::new("a.exe"), |_| {
                lookups += 1;
                art.clone()
            });
            assert_eq!(got, art);
        }
        assert_eq!(lookups, 1);
        disk.art(Path::new("b.exe"), |_| {
            lookups += 1;
            FoundArt::default()
        });
        assert_eq!(lookups, 2);
    }

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn preview_reuses_only_the_current_game_until_reload() {
        let mut disk = LibraryDisk::default();
        let a = Path::new("a.exe");
        let b = Path::new("b.exe");
        let steam = LaunchPlan::SteamApp { appid: 10 };
        assert_eq!(disk.preview(a, |_| steam), steam);
        assert_eq!(disk.preview(a, |_| panic!("redraw read manifests")), steam);
        assert_eq!(
            disk.preview(b, |_| LaunchPlan::External),
            LaunchPlan::External
        );
        assert_eq!(
            disk.preview(a, |_| LaunchPlan::External),
            LaunchPlan::External
        );
        disk = LibraryDisk::default();
        assert_eq!(disk.preview(a, |_| steam), steam);
    }

    #[test]
    fn dropped_exe_is_found_case_insensitively() {
        assert_eq!(
            dropped_executable(paths(&["notes.txt", r"C:\Games\Game.EXE", "b.exe"])),
            Some(PathBuf::from(r"C:\Games\Game.EXE"))
        );
    }

    #[test]
    fn dropped_non_executables_are_rejected() {
        assert_eq!(
            dropped_executable(paths(&["a.txt", "b.lnk", "noext"])),
            None
        );
        assert_eq!(dropped_executable(paths(&[])), None);
    }
}
