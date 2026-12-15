use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::i18n::Language;
use crate::session::GuestInputs;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentGame {
    pub name: String,
    pub path: PathBuf,
    pub args: Vec<String>,
    pub last_played: String,
}

/// Picture quality the host sets for every guest, Steam's `EStreamQualityPreference`.
/// Anything but `Automatic` locks the quality choice in the guests' Steam overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum StreamQuality {
    /// Each guest picks their own quality in Steam.
    #[default]
    Automatic,
    Fast,
    Balanced,
    Beautiful,
}

impl StreamQuality {
    pub const ALL: [StreamQuality; 4] = [
        StreamQuality::Automatic,
        StreamQuality::Fast,
        StreamQuality::Balanced,
        StreamQuality::Beautiful,
    ];

    /// The value `SetRemotePlayTogetherQualityOverride` takes (Steam UI's enum: -1, 1, 2, 3).
    pub fn steam_value(self) -> i32 {
        match self {
            StreamQuality::Automatic => -1,
            StreamQuality::Fast => 1,
            StreamQuality::Balanced => 2,
            StreamQuality::Beautiful => 3,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StreamQuality::Automatic => crate::i18n::tr("Guest picks", "Wybiera gość"),
            StreamQuality::Fast => crate::i18n::tr("Fast", "Szybka"),
            StreamQuality::Balanced => crate::i18n::tr("Balanced", "Zrównoważona"),
            StreamQuality::Beautiful => crate::i18n::tr("Beautiful", "Piękna"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GuestControllerMode {
    /// Decide per game (see `compat::detect_controller_support`)
    #[default]
    Auto,
    Disabled,
    Enabled,
}

/// Default for [`Config::window_bind_timeout_secs`].
pub const WINDOW_BIND_TIMEOUT_SECS: u32 = 45;

/// Sessions kept in [`Config::history`], newest first.
pub const HISTORY_LIMIT: usize = 50;

/// One finished session: what was played, when, for how long and with whom.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionRecord {
    pub path: PathBuf,
    pub name: String,
    /// When the session went live, in seconds since 1970 (UTC).
    pub started: u64,
    /// Time the session was live, rounded to whole minutes.
    pub minutes: u64,
    pub guests: Vec<SessionGuest>,
}

/// A guest of a past session. `steam` is 0 when Steam did not say who it was.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionGuest {
    pub steam: u64,
    pub name: String,
}

/// Choices made for one game. `None` follows the global setting.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct GameSettings {
    pub path: PathBuf,
    pub keyboard: Option<bool>,
    pub mouse: Option<bool>,
    pub controller: Option<GuestControllerMode>,
    /// Host bitrate per guest in Mbps; 0 keeps Steam's setting.
    pub bitrate_mbps: Option<u32>,
    /// A picture the user picked as the game's cover.
    pub cover: Option<PathBuf>,
    /// Pinned to the top of the library.
    pub favorite: bool,
    /// Saved argument lines to pick from before Play.
    pub arg_profiles: Vec<String>,
    /// Minutes in all finished sessions, kept apart from the capped, clearable history.
    pub session_minutes: u64,
}

impl GameSettings {
    /// Whether nothing is set, so the entry can go.
    pub fn is_empty(&self) -> bool {
        self.keyboard.is_none()
            && self.mouse.is_none()
            && self.controller.is_none()
            && self.bitrate_mbps.is_none()
            && self.cover.is_none()
            && !self.favorite
            && self.arg_profiles.is_empty()
            && self.session_minutes == 0
    }
}

/// Order of the library; favorites always come first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LibrarySort {
    /// Launched from here most recently first, then the rest by name
    #[default]
    Recent,
    Name,
    /// Most played first
    PlayTime,
}

/// How the library shows games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LibraryView {
    /// Cover art cards
    #[default]
    Grid,
    /// One row per game
    List,
}

/// User settings. Every field has a default, so configs written by other versions still load.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub language: Language,
    pub guest_controller_mode: GuestControllerMode,
    /// Guests may use the keyboard / mouse as soon as they join
    pub guest_keyboard: bool,
    pub guest_mouse: bool,
    /// Remote Play Together host override. Zero leaves Steam's bitrate setting alone.
    pub stream_bitrate_mbps: u32,
    pub stream_quality: StreamQuality,
    pub forward_motion: bool,
    pub motion_ip: String,
    pub motion_port: u16,
    /// Put each new guest link on the clipboard
    pub copy_link_automatically: bool,
    /// Ask GitHub once per start whether a newer release exists
    pub check_for_updates: bool,
    /// Hide the window to the notification area when a session starts
    pub hide_during_session: bool,
    /// Experimental: share only the window of a non-Steam game (through the Steam overlay)
    /// instead of the whole desktop
    pub window_stream: bool,
    /// Seconds a window-only session waits for Steam to pick up the game window before it
    /// shares the desktop instead; 0 never falls back. Only in `config.json`.
    pub window_bind_timeout_secs: u32,
    pub recent_games: Vec<RecentGame>,
    pub library_view: LibraryView,
    pub library_sort: LibrarySort,
    /// Per-game overrides, one entry per executable.
    pub games: Vec<GameSettings>,
    /// Finished sessions, newest first, at most [`HISTORY_LIMIT`].
    pub history: Vec<SessionRecord>,
    /// Never written to disk (`--demo`, whose library is made up).
    #[serde(skip)]
    pub read_only: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: Language::default(),
            guest_controller_mode: GuestControllerMode::default(),
            guest_keyboard: true,
            guest_mouse: true,
            stream_bitrate_mbps: 0,
            stream_quality: StreamQuality::Automatic,
            forward_motion: false,
            motion_ip: "127.0.0.1".into(),
            motion_port: 26760,
            copy_link_automatically: true,
            check_for_updates: true,
            hide_during_session: false,
            window_stream: false,
            window_bind_timeout_secs: WINDOW_BIND_TIMEOUT_SECS,
            recent_games: Vec::new(),
            library_view: LibraryView::Grid,
            library_sort: LibrarySort::Recent,
            games: Vec::new(),
            history: Vec::new(),
            read_only: false,
        }
    }
}

impl Config {
    /// Whether a window-only session falls back to the desktop (the Settings switch).
    pub fn window_fallback(&self) -> bool {
        self.window_bind_timeout_secs != 0
    }

    /// Turning the switch on restores the default wait unless `config.json` set its own.
    pub fn set_window_fallback(&mut self, on: bool) {
        self.window_bind_timeout_secs = match (on, self.window_bind_timeout_secs) {
            (false, _) => 0,
            (true, 0) => WINDOW_BIND_TIMEOUT_SECS,
            (true, secs) => secs,
        };
    }

    pub fn stream_bitrate_kbps(mbps: u32) -> Result<Option<i32>> {
        match mbps {
            0 => Ok(None),
            1..=250 => Ok(Some((mbps * 1000) as i32)),
            _ => anyhow::bail!("Remote Play bitrate must be between 0 and 250 Mbps"),
        }
    }

    pub fn config_path() -> PathBuf {
        let base = dirs_fallback().unwrap_or_else(|| PathBuf::from("."));
        let dir = base.join("RemotePlayForever");
        let _ = std::fs::create_dir_all(&dir);
        dir.join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if path.exists()
            && let Ok(content) = std::fs::read_to_string(&path)
            && let Ok(cfg) = serde_json::from_str::<Config>(&content)
        {
            return cfg;
        }
        // First start: follow the system language until the user picks one.
        let default = Self {
            language: crate::i18n::system_language(),
            ..Self::default()
        };
        let _ = default.save();
        default
    }

    /// Write the config to [`Config::config_path`]; a read-only config is not written.
    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::config_path())
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        if self.read_only {
            return Ok(());
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let content =
            serde_json::to_string_pretty(self).context("Could not serialize the config")?;
        std::fs::write(path, content)
            .with_context(|| format!("Could not write {}", path.display()))?;
        Ok(())
    }

    /// Keep a finished session at the front of the history and add its time to the game's
    /// total. Only in memory: the caller saves.
    pub fn record_session(&mut self, record: SessionRecord) {
        self.edit_game(&record.path, |g| {
            g.session_minutes = g.session_minutes.saturating_add(record.minutes);
        });
        self.history.insert(0, record);
        self.history.truncate(HISTORY_LIMIT);
    }

    /// The sessions of the game at `path`, newest first.
    pub fn sessions_of<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a SessionRecord> {
        self.history
            .iter()
            .filter(move |r| same_path(&r.path, path))
    }

    /// Minutes the game at `path` spent in sessions, all of them: not only those still in the
    /// history.
    pub fn session_minutes(&self, path: &Path) -> u64 {
        self.game(path).map_or(0, |g| g.session_minutes)
    }

    /// Put `path` on top of the recent games. Only in memory: the caller saves.
    ///
    /// The list is not capped: it is also the library's list of non-Steam games, and a cap
    /// would drop the oldest of them from the library.
    pub fn add_recent(&mut self, path: &Path, args: &[String]) {
        self.forget(path);
        self.recent_games.insert(
            0,
            RecentGame {
                name: game_name(path),
                path: path.to_path_buf(),
                args: args.to_vec(),
                last_played: chrono_now(),
            },
        );
    }

    /// Add `path` to the library without launching it: on top, never played. `false` when it
    /// is there already (case ignored), which leaves its entry as it was. Only in memory.
    pub fn add_game(&mut self, path: &Path) -> bool {
        if self.recent_games.iter().any(|g| same_path(&g.path, path)) {
            return false;
        }
        self.recent_games.insert(
            0,
            RecentGame {
                name: game_name(path),
                path: path.to_path_buf(),
                args: Vec::new(),
                last_played: String::new(),
            },
        );
        true
    }

    /// Whether any game was launched from this app (as far as the list remembers).
    pub fn has_recent(&self) -> bool {
        self.recent_games.iter().any(|g| !g.last_played.is_empty())
    }

    /// Forget when games were launched; they stay in the library. Only in memory.
    pub fn clear_recent(&mut self) {
        for game in &mut self.recent_games {
            game.last_played.clear();
        }
    }

    /// Drop one entry from the recent games list. Only in memory: the caller saves.
    pub fn remove_recent(&mut self, path: &Path) {
        self.forget(path);
    }

    fn forget(&mut self, path: &Path) {
        self.recent_games.retain(|g| !same_path(&g.path, path));
    }

    /// The overrides saved for the game at `path`, if any.
    pub fn game(&self, path: &Path) -> Option<&GameSettings> {
        self.games.iter().find(|g| same_path(&g.path, path))
    }

    /// Change the overrides of the game at `path`; an entry left empty is dropped.
    /// Only in memory: the caller saves.
    pub fn edit_game(&mut self, path: &Path, edit: impl FnOnce(&mut GameSettings)) {
        let ix = match self.games.iter().position(|g| same_path(&g.path, path)) {
            Some(ix) => ix,
            None => {
                self.games.push(GameSettings {
                    path: path.to_path_buf(),
                    ..GameSettings::default()
                });
                self.games.len() - 1
            }
        };
        edit(&mut self.games[ix]);
        if self.games[ix].is_empty() {
            self.games.remove(ix);
        }
    }

    /// Keep `args` as an argument profile of the game at `path`. Blank or already saved
    /// lines (spacing aside) are not added. Only in memory: the caller saves.
    pub fn save_profile(&mut self, path: &Path, args: &str) -> bool {
        let line = normalize_args(args);
        if line.is_empty()
            || self
                .game(path)
                .is_some_and(|g| g.arg_profiles.contains(&line))
        {
            return false;
        }
        self.edit_game(path, |g| g.arg_profiles.push(line));
        true
    }

    /// Forget the argument profile `args` of the game at `path`. Only in memory.
    pub fn remove_profile(&mut self, path: &Path, args: &str) {
        let line = normalize_args(args);
        self.edit_game(path, |g| g.arg_profiles.retain(|p| *p != line));
    }

    /// The controller mode for `path`: its own, or the global one.
    pub fn controller_mode(&self, path: &Path) -> GuestControllerMode {
        self.game(path)
            .and_then(|g| g.controller)
            .unwrap_or(self.guest_controller_mode)
    }

    pub fn resolve_controller_allowed(&self, target_path: &Path) -> bool {
        match self.controller_mode(target_path) {
            GuestControllerMode::Auto => crate::compat::detect_controller_support(target_path),
            GuestControllerMode::Disabled => false,
            GuestControllerMode::Enabled => true,
        }
    }

    /// What guests may use when they join a session for `target_path`.
    pub fn guest_inputs(&self, target_path: &Path) -> GuestInputs {
        let game = self.game(target_path);
        GuestInputs {
            keyboard: game.and_then(|g| g.keyboard).unwrap_or(self.guest_keyboard),
            mouse: game.and_then(|g| g.mouse).unwrap_or(self.guest_mouse),
            controller: self.resolve_controller_allowed(target_path),
        }
    }

    /// Host bitrate per guest (Mbps) for a session of `target_path`; 0 keeps Steam's setting.
    pub fn bitrate_mbps(&self, target_path: &Path) -> u32 {
        self.game(target_path)
            .and_then(|g| g.bitrate_mbps)
            .unwrap_or(self.stream_bitrate_mbps)
    }
}

/// An argument line with single spaces, as launches split it.
pub fn normalize_args(args: &str) -> String {
    args.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The name a non-Steam game is listed under: its file name without `.exe`.
fn game_name(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Game")
        .to_string()
}

/// Windows paths compare case-insensitively.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

fn dirs_fallback() -> Option<PathBuf> {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return Some(PathBuf::from(appdata));
    }
    if let Ok(userprofile) = std::env::var("USERPROFILE") {
        return Some(PathBuf::from(userprofile).join(".config"));
    }
    None
}

pub(crate) fn chrono_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format_utc(secs)
}

/// Unix seconds -> "YYYY-MM-DD HH:MM" (UTC), without pulling in a date crate.
pub(crate) fn format_utc(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;

    // Civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);

    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rem / 3600,
        (rem % 3600) / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_fallback_switch_keeps_a_custom_wait_and_off_means_zero() {
        let mut cfg = Config::default();
        assert!(cfg.window_fallback());
        cfg.set_window_fallback(false);
        assert_eq!(cfg.window_bind_timeout_secs, 0);
        assert!(!cfg.window_fallback());
        cfg.set_window_fallback(true);
        assert_eq!(cfg.window_bind_timeout_secs, WINDOW_BIND_TIMEOUT_SECS);
        cfg.window_bind_timeout_secs = 120;
        cfg.set_window_fallback(true);
        assert_eq!(cfg.window_bind_timeout_secs, 120);
    }

    #[test]
    fn stream_quality_maps_to_steams_quality_values_and_round_trips() {
        let values: Vec<i32> = StreamQuality::ALL.iter().map(|q| q.steam_value()).collect();
        assert_eq!(values, vec![-1, 1, 2, 3]);
        for quality in StreamQuality::ALL {
            let cfg = Config {
                stream_quality: quality,
                ..Config::default()
            };
            let back: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
            assert_eq!(back.stream_quality, quality);
        }
    }

    #[test]
    fn format_utc_known_dates() {
        assert_eq!(format_utc(0), "1970-01-01 00:00");
        assert_eq!(format_utc(951_782_400), "2000-02-29 00:00");
        assert_eq!(format_utc(1_735_689_599), "2024-12-31 23:59");
        assert_eq!(format_utc(1_791_831_298), "2026-10-12 18:54");
    }

    #[test]
    fn defaults_are_english_with_keyboard_and_mouse_for_guests() {
        let cfg = Config::default();
        assert_eq!(cfg.language, Language::English);
        assert_eq!(cfg.guest_controller_mode, GuestControllerMode::Auto);
        assert!(cfg.guest_keyboard && cfg.guest_mouse && cfg.copy_link_automatically);
        assert!(!cfg.forward_motion);
        assert_eq!(
            (cfg.motion_ip.as_str(), cfg.motion_port),
            ("127.0.0.1", 26760)
        );
        assert!(cfg.check_for_updates);
    }

    #[test]
    fn config_from_an_older_version_gets_update_checks_on() {
        let cfg: Config = serde_json::from_str(r#"{"language":"Polish"}"#).unwrap();
        assert!(cfg.check_for_updates);
        assert_eq!(cfg.language, Language::Polish);
        assert_eq!(cfg.library_view, LibraryView::Grid);
    }

    #[test]
    fn remove_recent_drops_only_that_entry() {
        let mut cfg = Config::default();
        for name in ["a", "b", "c"] {
            cfg.recent_games.push(RecentGame {
                name: name.into(),
                path: PathBuf::from(format!("{name}.exe")),
                args: vec![],
                last_played: String::new(),
            });
        }
        cfg.remove_recent(Path::new("B.EXE"));
        let names: Vec<_> = cfg.recent_games.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(names, ["a", "c"]);
    }

    #[test]
    fn relaunching_a_game_under_another_case_moves_it_to_the_top_once() {
        let mut cfg = Config::default();
        cfg.add_recent(Path::new(r"C:\Games\a.exe"), &[]);
        cfg.add_recent(Path::new(r"C:\Games\b.exe"), &[]);
        cfg.add_recent(Path::new(r"c:\games\A.EXE"), &["-x".into()]);
        let paths: Vec<_> = cfg.recent_games.iter().map(|g| g.path.clone()).collect();
        assert_eq!(
            paths,
            [
                PathBuf::from(r"c:\games\A.EXE"),
                PathBuf::from(r"C:\Games\b.exe")
            ]
        );
        assert_eq!(cfg.recent_games[0].args, ["-x"]);
    }

    #[test]
    fn an_added_game_joins_the_library_unplayed_and_only_once() {
        let mut cfg = Config::default();
        cfg.add_recent(Path::new(r"C:\Games\old.exe"), &[]);
        assert!(cfg.add_game(Path::new(r"C:\Games\New Game.exe")));
        assert!(!cfg.add_game(Path::new(r"c:\games\new game.EXE")));
        assert!(!cfg.add_game(Path::new(r"C:\GAMES\OLD.exe")));
        let first = &cfg.recent_games[0];
        assert_eq!(first.name, "New Game");
        assert_eq!(first.last_played, "", "added, not played");
        assert_eq!(cfg.recent_games.len(), 2);
        assert!(
            !cfg.recent_games[1].last_played.is_empty(),
            "keeps its launch"
        );
    }

    #[test]
    fn clearing_recent_games_keeps_them_in_the_library() {
        let mut cfg = Config::default();
        cfg.add_recent(Path::new(r"C:\Games\a.exe"), &["-w".into()]);
        cfg.add_game(Path::new(r"C:\Games\b.exe"));
        assert!(cfg.has_recent());
        cfg.clear_recent();
        assert!(!cfg.has_recent());
        assert_eq!(cfg.recent_games.len(), 2);
        assert!(cfg.recent_games.iter().all(|g| g.last_played.is_empty()));
        assert_eq!(cfg.recent_games[1].args, ["-w"], "saved arguments stay");
    }

    #[test]
    fn launching_many_games_keeps_every_game_in_the_library() {
        let mut cfg = Config::default();
        assert!(cfg.add_game(Path::new(r"C:\Games\added.exe")));
        for i in 0..20 {
            cfg.add_recent(Path::new(&format!(r"C:\Games\g{i}.exe")), &[]);
        }
        assert_eq!(cfg.recent_games.len(), 21);
        assert!(
            cfg.recent_games
                .iter()
                .any(|g| g.path == Path::new(r"C:\Games\added.exe"))
        );
    }

    #[test]
    fn a_read_only_config_is_never_written() {
        let dir = std::env::temp_dir().join(format!("rpf-config-{}", std::process::id()));
        let path = dir.join("config.json");
        let mut cfg = Config {
            read_only: true,
            ..Config::default()
        };
        cfg.add_recent(Path::new("game.exe"), &[]);
        cfg.save_to(&path).unwrap();
        assert!(!path.exists());

        cfg.read_only = false;
        cfg.save_to(&path).unwrap();
        let saved: Config = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved.recent_games.len(), 1);
        assert!(!saved.read_only);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn partial_config_loads_with_defaults_and_ignores_unknown_fields() {
        let json = r#"{"guest_controller_mode":"Disabled","guest_mouse":false,"something_else":1}"#;
        let cfg: Config = serde_json::from_str(json).unwrap();
        assert_eq!(cfg.guest_controller_mode, GuestControllerMode::Disabled);
        assert!(!cfg.guest_mouse);
        assert!(cfg.guest_keyboard);
        assert_eq!(cfg.language, Language::English);
        assert!(cfg.recent_games.is_empty());
        assert_eq!(cfg.stream_bitrate_mbps, 0);
    }

    #[test]
    fn stream_bitrate_units_and_bounds() {
        assert_eq!(Config::stream_bitrate_kbps(0).unwrap(), None);
        assert_eq!(Config::stream_bitrate_kbps(50).unwrap(), Some(50_000));
        assert_eq!(Config::stream_bitrate_kbps(250).unwrap(), Some(250_000));
        assert!(Config::stream_bitrate_kbps(251).is_err());
        assert!(Config::stream_bitrate_kbps(u32::MAX).is_err());
        let cfg: Config = serde_json::from_str(r#"{"stream_bitrate_mbps":25}"#).unwrap();
        assert_eq!(
            cfg.stream_quality,
            StreamQuality::Automatic,
            "older configs"
        );
        assert_eq!(cfg.window_bind_timeout_secs, 45, "older configs");
        let saved = serde_json::to_string(&cfg).unwrap();
        assert_eq!(
            serde_json::from_str::<Config>(&saved)
                .unwrap()
                .stream_bitrate_mbps,
            25
        );
    }

    #[test]
    fn a_game_overrides_only_what_it_sets() {
        let mut cfg = Config {
            guest_keyboard: true,
            guest_mouse: true,
            guest_controller_mode: GuestControllerMode::Disabled,
            stream_bitrate_mbps: 30,
            ..Config::default()
        };
        let game = Path::new(r"C:\Games\a.exe");
        cfg.edit_game(game, |g| {
            g.mouse = Some(false);
            g.controller = Some(GuestControllerMode::Enabled);
            g.bitrate_mbps = Some(0);
        });
        let inputs = cfg.guest_inputs(Path::new(r"c:\games\A.EXE"));
        assert!(inputs.keyboard && !inputs.mouse && inputs.controller);
        assert_eq!(cfg.bitrate_mbps(game), 0);

        let other = Path::new(r"C:\Games\b.exe");
        let inputs = cfg.guest_inputs(other);
        assert!(inputs.keyboard && inputs.mouse && !inputs.controller);
        assert_eq!(cfg.bitrate_mbps(other), 30);
        assert_eq!(cfg.controller_mode(other), GuestControllerMode::Disabled);
    }

    #[test]
    fn history_keeps_the_newest_sessions_and_sums_minutes_per_game() {
        let mut cfg = Config::default();
        let record = |path: &str, minutes| SessionRecord {
            path: path.into(),
            minutes,
            ..SessionRecord::default()
        };
        for i in 0..HISTORY_LIMIT as u64 + 5 {
            cfg.record_session(record(if i % 2 == 0 { "a.exe" } else { "b.exe" }, i));
        }
        assert_eq!(cfg.history.len(), HISTORY_LIMIT);
        assert_eq!(cfg.history[0].minutes, HISTORY_LIMIT as u64 + 4);
        // The 5 oldest (minutes 0..5) fell off the history but still count as play time.
        assert_eq!(
            cfg.sessions_of(Path::new("A.EXE"))
                .map(|r| r.minutes)
                .sum::<u64>(),
            (6..=54).step_by(2).sum::<u64>()
        );
        assert_eq!(
            cfg.session_minutes(Path::new("A.EXE")),
            (0..=54).step_by(2).sum::<u64>()
        );
        assert_eq!(
            cfg.sessions_of(Path::new("b.exe")).next().unwrap().minutes,
            53
        );
        assert_eq!(cfg.session_minutes(Path::new("c.exe")), 0);
        cfg.history.clear();
        assert_eq!(
            cfg.session_minutes(Path::new("b.exe")),
            (1..=53).step_by(2).sum::<u64>(),
            "clearing the history keeps play time"
        );
    }

    #[test]
    fn argument_profiles_are_kept_once_and_removed_by_content() {
        let mut cfg = Config::default();
        let game = Path::new("a.exe");
        assert!(cfg.save_profile(game, "-windowed  -nosound"));
        assert!(!cfg.save_profile(Path::new("A.EXE"), " -windowed -nosound "));
        assert!(!cfg.save_profile(game, "   "));
        assert!(cfg.save_profile(game, "-dx11"));
        assert_eq!(
            cfg.game(game).unwrap().arg_profiles,
            ["-windowed -nosound", "-dx11"]
        );
        cfg.remove_profile(game, "-windowed   -nosound");
        assert_eq!(cfg.game(game).unwrap().arg_profiles, ["-dx11"]);
        cfg.remove_profile(game, "-dx11");
        assert!(cfg.games.is_empty());
    }

    #[test]
    fn a_game_entry_with_nothing_set_is_dropped() {
        let mut cfg = Config::default();
        let game = Path::new("a.exe");
        cfg.edit_game(game, |g| g.keyboard = Some(false));
        cfg.edit_game(Path::new("A.EXE"), |g| g.bitrate_mbps = Some(10));
        assert_eq!(cfg.games.len(), 1);
        cfg.edit_game(game, |g| {
            g.keyboard = None;
            g.bitrate_mbps = None;
        });
        assert!(cfg.games.is_empty());
        cfg.edit_game(game, |_| {});
        assert!(cfg.games.is_empty());
    }

    #[test]
    fn game_settings_survive_a_save_and_older_configs_have_none() {
        let mut cfg = Config::default();
        cfg.edit_game(Path::new("a.exe"), |g| {
            g.controller = Some(GuestControllerMode::Auto);
            g.cover = Some(PathBuf::from("cover.png"));
        });
        let back: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(back.games, cfg.games);
        let old: Config = serde_json::from_str(r#"{"guest_mouse":false}"#).unwrap();
        assert!(old.games.is_empty());
    }

    #[test]
    fn guest_inputs_follow_settings() {
        let cfg = Config {
            guest_keyboard: false,
            guest_controller_mode: GuestControllerMode::Enabled,
            ..Config::default()
        };
        let inputs = cfg.guest_inputs(Path::new("game.exe"));
        assert_eq!(
            inputs,
            GuestInputs {
                keyboard: false,
                mouse: true,
                controller: true
            }
        );
    }
}
