//! The game library: recent games and installed Steam games merged into one list, and its page.

use super::{Shell, mono, muted_text};
use crate::config::{GuestControllerMode, RecentGame};
use crate::i18n::tr;
use crate::runner::LaunchPlan;
use crate::steam::SteamApp;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable, StyledExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Steam { appid: u32 },
    Custom,
}

/// One launchable game in the library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub source: Source,
    /// Arguments used the last time, from the recent list.
    pub args: Vec<String>,
    /// UTC timestamp of the last launch from this app; `None` if never launched here.
    pub last_played: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    All,
    Recent,
    Steam,
    Custom,
}

impl Filter {
    pub const ALL: [Filter; 4] = [Filter::All, Filter::Recent, Filter::Steam, Filter::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Filter::All => tr("All", "Wszystkie"),
            Filter::Recent => tr("Recent", "Ostatnie"),
            Filter::Steam => "Steam",
            Filter::Custom => tr("Other", "Inne"),
        }
    }

    pub fn matches(self, entry: &Entry) -> bool {
        match self {
            Filter::All => true,
            Filter::Recent => entry.last_played.is_some(),
            Filter::Steam => matches!(entry.source, Source::Steam { .. }),
            Filter::Custom => entry.source == Source::Custom,
        }
    }
}

/// Windows paths compare case-insensitively.
pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// Recent games first (most recent on top), then the remaining Steam games by name.
/// A Steam game that was launched before keeps its Steam source and gains the recent data.
/// `exists` filters out games whose executable is gone.
pub fn build_entries(
    recent: &[RecentGame],
    steam: &[SteamApp],
    exists: impl Fn(&Path) -> bool,
) -> Vec<Entry> {
    let playable_steam: Vec<(&SteamApp, &PathBuf)> = steam
        .iter()
        .filter(|a| a.appid != crate::runner::NON_STEAM_SESSION_APPID)
        .filter_map(|a| a.executable.as_ref().map(|exe| (a, exe)))
        .collect();

    let mut entries: Vec<Entry> = Vec::new();
    for game in recent.iter().filter(|g| exists(&g.path)) {
        if entries.iter().any(|e| same_path(&e.path, &game.path)) {
            continue;
        }
        let steam_app = playable_steam
            .iter()
            .find(|(_, exe)| same_path(exe, &game.path));
        entries.push(Entry {
            name: steam_app.map_or_else(|| game.name.clone(), |(a, _)| a.name.clone()),
            path: game.path.clone(),
            source: steam_app.map_or(Source::Custom, |(a, _)| Source::Steam { appid: a.appid }),
            args: game.args.clone(),
            last_played: (!game.last_played.is_empty()).then(|| game.last_played.clone()),
        });
    }

    let mut rest: Vec<Entry> = playable_steam
        .into_iter()
        .filter(|(_, exe)| !entries.iter().any(|e| same_path(&e.path, exe)))
        .map(|(a, exe)| Entry {
            name: a.name.clone(),
            path: exe.clone(),
            source: Source::Steam { appid: a.appid },
            args: Vec::new(),
            last_played: None,
        })
        .collect();
    rest.sort_by_key(|e| e.name.to_lowercase());
    entries.extend(rest);
    entries
}

/// Entries that pass the filter and contain `query` in their name (case-insensitive).
pub fn visible<'a>(entries: &'a [Entry], filter: Filter, query: &str) -> Vec<&'a Entry> {
    let query = query.trim().to_lowercase();
    entries
        .iter()
        .filter(|e| filter.matches(e))
        .filter(|e| query.is_empty() || e.name.to_lowercase().contains(&query))
        .collect()
}

/// Up to two letters for a game's tile: the first letters of its first two words.
pub fn initials(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

/// A hue in 0..1 for a game's tile; the same name always gets the same hue.
pub fn tile_hue(name: &str) -> f32 {
    (crc32fast::hash(name.as_bytes()) % 360) as f32 / 360.
}

/// A tinted square with the game's initials, `size` pixels wide.
fn game_tile(name: &str, size: f32, cx: &App) -> Div {
    let theme = cx.theme();
    let hue = tile_hue(name);
    let (bg, fg) = if theme.mode.is_dark() {
        (hsla(hue, 0.45, 0.24, 1.), hsla(hue, 0.7, 0.82, 1.))
    } else {
        (hsla(hue, 0.7, 0.9, 1.), hsla(hue, 0.6, 0.3, 1.))
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(theme.radius)
        .bg(bg)
        .text_color(fg)
        .font_semibold()
        .when(size >= 40., |d| d.text_base())
        .when(size < 40., |d| d.text_xs())
        .child(initials(name))
}

pub fn count(entries: &[Entry], filter: Filter) -> usize {
    entries.iter().filter(|e| filter.matches(e)).count()
}

pub fn controller_mode_name(mode: GuestControllerMode) -> &'static str {
    match mode {
        GuestControllerMode::Auto => tr("Automatic", "Automatycznie"),
        GuestControllerMode::Enabled => tr("On", "Włączony"),
        GuestControllerMode::Disabled => tr("Off", "Wyłączony"),
    }
}

pub const CONTROLLER_MODES: [GuestControllerMode; 3] = [
    GuestControllerMode::Auto,
    GuestControllerMode::Enabled,
    GuestControllerMode::Disabled,
];

impl Shell {
    pub(super) fn render_library(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .size_full()
            .min_h_0()
            .items_start()
            .child(self.render_game_list(cx))
            .child(self.render_launch_panel(window, cx))
    }

    fn render_game_list(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = &self.entries;
        let query = self.search_input.read(cx).value();
        let shown = visible(entries, self.filter, &query);
        let selected = self.selected_path(cx);
        let session_active = self.session_active();
        let filter = self.filter;

        let filters = ButtonGroup::new("library-filter")
            .outline()
            .small()
            .children(Filter::ALL.iter().map(|f| {
                Button::new(("filter", *f as usize))
                    .label(format!("{}  {}", f.label(), count(entries, *f)))
                    .selected(*f == filter)
            }))
            .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                if let Some(ix) = picked.first() {
                    this.filter = Filter::ALL[*ix];
                    cx.notify();
                }
            }));

        let empty_text = if !query.trim().is_empty() {
            tr(
                "No games match the search.",
                "Brak gier pasujących do wyszukiwania.",
            )
        } else if filter == Filter::Recent || (filter == Filter::Custom && !self.steam_found) {
            tr(
                "Nothing yet. Games you launch show up here.",
                "Brak historii. Uruchomione gry pojawią się tutaj.",
            )
        } else if !self.steam_found && filter == Filter::Steam {
            tr(
                "Steam was not found on this computer.",
                "Nie znaleziono Steam na tym komputerze.",
            )
        } else if filter == Filter::Custom {
            tr(
                "Games you add by path or drop on the window show up here.",
                "Gry dodane przez ścieżkę albo upuszczone na okno pojawią się tutaj.",
            )
        } else {
            tr(
                "No games yet. Add one with the panel on the right, or drop its .exe on this window.",
                "Brak gier. Dodaj grę w panelu po prawej albo upuść jej plik .exe na okno.",
            )
        };

        let rows: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(ix, entry)| {
                let is_selected = selected
                    .as_deref()
                    .is_some_and(|p| same_path(p, &entry.path));
                self.render_row(ix, entry, is_selected, session_active, cx)
                    .into_any_element()
            })
            .collect();

        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                v_flex()
                    .gap_3()
                    .px_6()
                    .pt_5()
                    .pb_3()
                    .child(
                        h_flex().gap_3().child(
                            div().flex_1().child(
                                Input::new(&self.search_input).cleanable(true).prefix(
                                    Icon::new(IconName::Search)
                                        .small()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                            ),
                        ),
                    )
                    .child(filters),
            )
            .child(
                v_flex()
                    .id("library-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_4()
                    .pb_4()
                    .gap_px()
                    .when(rows.is_empty(), |this| {
                        this.child(
                            v_flex()
                                .items_center()
                                .justify_center()
                                .gap_2()
                                .py_16()
                                .child(
                                    Icon::new(IconName::Gamepad2)
                                        .large()
                                        .text_color(cx.theme().muted_foreground),
                                )
                                .child(muted_text(empty_text, cx)),
                        )
                    })
                    .children(rows),
            )
    }

    fn render_row(
        &self,
        ix: usize,
        entry: &Entry,
        is_selected: bool,
        session_active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (tag, detail) = match entry.source {
            Source::Steam { appid } => (
                Tag::secondary().small().child("Steam"),
                format!("AppID {appid}"),
            ),
            Source::Custom => (
                Tag::secondary().small().child(tr("Other", "Inne")),
                entry.path.display().to_string(),
            ),
        };
        let path = entry.path.clone();
        let args = entry.args.join(" ");
        let launch_path = entry.path.clone();
        let launch_args = args.clone();
        let remove_path = entry.path.clone();
        let is_recent = entry.last_played.is_some();

        h_flex()
            .id(("game-row", ix))
            .group("game-row")
            .gap_3()
            .px_3()
            .py_2()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.transparent)
            .cursor_pointer()
            .hover(|s| s.bg(theme.list_hover))
            .when(is_selected, |s| {
                s.bg(theme.list_active)
                    .border_color(theme.list_active_border)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_game(&path, &args, window, cx);
            }))
            .child(game_tile(&entry.name, 32., cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .truncate()
                                    .child(entry.name.clone()),
                            )
                            .child(tag),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(mono(detail, cx)),
                    ),
            )
            .when_some(entry.last_played.clone(), |this, when| {
                this.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{when} UTC")),
                )
            })
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .when(is_recent, |this| {
                        this.child(
                            Button::new(("remove", ix))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .tooltip(tr("Remove from the list", "Usuń z listy"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.config.remove_recent(&remove_path);
                                    this.refresh_entries();
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new(("play", ix))
                            .outline()
                            .small()
                            .icon(IconName::Play)
                            .label(tr("Play", "Graj"))
                            .disabled(session_active)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select_game(&launch_path, &launch_args, window, cx);
                                this.launch_from_inputs(cx);
                            })),
                    ),
            )
    }

    fn render_launch_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let _ = window;
        let path_text = self.path_input.read(cx).value().to_string();
        let path = crate::runner::clean_target_path(Path::new(&path_text));
        let has_path_text = !path_text.trim().is_empty();
        let has_selected = has_path_text && self.game_exists(&path);
        let session_active = self.session_active();
        let entry = self
            .entries
            .iter()
            .find(|e| has_selected && same_path(&e.path, &path))
            .cloned();
        let theme = cx.theme().clone();

        let title = entry
            .as_ref()
            .map(|e| e.name.clone())
            .or_else(|| {
                has_selected.then(|| {
                    path.file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
            })
            .unwrap_or_else(|| tr("Launch a game", "Uruchom grę").to_string());

        let (plan_color, plan_icon, plan_text): (Hsla, IconName, String) = if has_selected {
            match self.plan_for(&path) {
                LaunchPlan::SteamApp { appid } => (
                    theme.success,
                    IconName::CircleCheck,
                    format!(
                        "{} (AppID {appid}). {}",
                        tr("Steam game", "Gra ze Steam"),
                        tr(
                            "Steam starts it, guests see the game window.",
                            "Wystartuje przez Steam, goście zobaczą okno gry."
                        ),
                    ),
                ),
                LaunchPlan::External => (
                    theme.info,
                    IconName::Info,
                    tr(
                        "Non-Steam game. Runs with the Steam overlay (Shift+Tab, guest controllers); guests see your whole desktop.",
                        "Gra spoza Steam. Wystartuje z nakładką Steam (Shift+Tab, pady gości), goście zobaczą cały pulpit.",
                    )
                    .to_string(),
                ),
            }
        } else if has_path_text {
            (
                theme.danger,
                IconName::CircleX,
                tr("No such file.", "Nie ma takiego pliku.").to_string(),
            )
        } else {
            (
                theme.muted_foreground,
                IconName::Info,
                tr(
                    "Pick a game in the list, browse for its .exe, or drop the file on this window.",
                    "Wybierz grę z listy, wskaż jej plik .exe albo upuść go na okno.",
                )
                .to_string(),
            )
        };

        let mode = self.config.guest_controller_mode;
        let auto_caption = match mode {
            GuestControllerMode::Auto if has_selected => {
                Some(if self.config.resolve_controller_allowed(&path) {
                    tr("This game: on", "Ta gra: włączony")
                } else {
                    tr("This game: off", "Ta gra: wyłączony")
                })
            }
            GuestControllerMode::Auto => Some(tr("Detected per game", "Wykrywany dla gry")),
            GuestControllerMode::Enabled => None,
            GuestControllerMode::Disabled => Some(tr(
                "Guests use keyboard and mouse only",
                "Goście używają tylko klawiatury i myszy",
            )),
        };

        let shortcut_path = path.clone();

        v_flex()
            .id("launch-panel")
            .flex_none()
            .w(px(340.))
            .h_full()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(theme.border)
            .px_5()
            .py_5()
            .gap_5()
            .child(
                h_flex()
                    .gap_3()
                    .when_some(entry.as_ref(), |this, e| {
                        this.child(game_tile(&e.name, 44., cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_lg()
                            .font_semibold()
                            .truncate()
                            .child(title),
                    ),
            )
            .child(
                v_flex().gap_1().child(
                    h_flex()
                        .gap_2()
                        .items_start()
                        .text_xs()
                        .text_color(plan_color)
                        .child(Icon::new(plan_icon).xsmall().mt(px(2.)))
                        .child(div().flex_1().min_w_0().child(plan_text)),
                ),
            )
            .child(
                field(tr("Executable", "Plik gry"), &theme).child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().min_w_0().child(Input::new(&self.path_input)))
                        .child(
                            Button::new("browse")
                                .outline()
                                .icon(IconName::FolderOpen)
                                .tooltip(tr("Browse...", "Przeglądaj..."))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.browse(window, cx);
                                })),
                        ),
                ),
            )
            .child(field(tr("Arguments", "Argumenty"), &theme).child(Input::new(&self.args_input)))
            .child(
                field(tr("Guest controller", "Kontroler dla gości"), &theme)
                    .child(self.controller_segments("launch-controller", cx))
                    .when_some(auto_caption, |this, caption| {
                        this.child(muted_text(caption, cx).text_xs())
                    }),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        Button::new("launch")
                            .success()
                            .large()
                            .w_full()
                            .icon(IconName::Play)
                            .label(tr(
                                "Launch with Remote Play Together",
                                "Uruchom z Remote Play Together",
                            ))
                            .disabled(!has_selected || session_active)
                            .on_click(cx.listener(|this, _, _, cx| this.launch_from_inputs(cx))),
                    )
                    .when(
                        self.steam_found && !self.steam_running && !session_active,
                        |this| {
                            this.child(div().text_xs().text_color(theme.warning).child(tr(
                                "Steam is not running. Start it and sign in first.",
                                "Steam nie działa. Najpierw uruchom go i zaloguj się.",
                            )))
                        },
                    )
                    .when(session_active, |this| {
                        this.child(
                            muted_text(
                                tr(
                                    "A session is running. End it to launch another game.",
                                    "Sesja trwa. Zakończ ją, aby uruchomić kolejną grę.",
                                ),
                                cx,
                            )
                            .text_xs(),
                        )
                    }),
            )
            .child(
                Button::new("shortcut")
                    .ghost()
                    .small()
                    .icon(IconName::Monitor)
                    .label(tr("Create desktop shortcut", "Utwórz skrót na pulpicie"))
                    .tooltip(tr(
                        "Double-clicking the shortcut launches this game and opens a session.",
                        "Dwuklik w skrót uruchamia tę grę i od razu otwiera sesję.",
                    ))
                    .disabled(!has_selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.create_shortcut(&shortcut_path);
                        cx.notify();
                    })),
            )
    }

    /// Segmented Auto / On / Off control bound to the guest controller setting; saves on change.
    pub(super) fn controller_segments(
        &self,
        id: &'static str,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let current = self.config.guest_controller_mode;
        ButtonGroup::new(id)
            .outline()
            .small()
            .children(CONTROLLER_MODES.iter().enumerate().map(|(ix, mode)| {
                Button::new((id, ix))
                    .label(controller_mode_name(*mode))
                    .selected(*mode == current)
            }))
            .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                if let Some(ix) = picked.first() {
                    this.config.guest_controller_mode = CONTROLLER_MODES[*ix];
                    this.save_config();
                    cx.notify();
                }
            }))
    }
}

/// A labelled form field column.
fn field(label: &'static str, theme: &gpui_kit::component::Theme) -> Div {
    v_flex().gap_1p5().child(
        div()
            .text_xs()
            .font_medium()
            .text_color(theme.muted_foreground)
            .child(label),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    // The window toolkit's glob export carries its own `test` macro; keep the standard one.
    use std::prelude::v1::test;

    fn recent(name: &str, path: &str, when: &str) -> RecentGame {
        RecentGame {
            name: name.into(),
            path: PathBuf::from(path),
            args: vec!["-x".into()],
            last_played: when.into(),
        }
    }

    fn steam(name: &str, appid: u32, exe: Option<&str>) -> SteamApp {
        SteamApp {
            name: name.into(),
            appid,
            install_dir: PathBuf::from(r"C:\Steam\common").join(name),
            executable: exe.map(PathBuf::from),
        }
    }

    #[test]
    fn recent_games_come_first_then_steam_games_by_name() {
        let entries = build_entries(
            &[recent("Custom", r"C:\Games\custom.exe", "2026-11-30 20:00")],
            &[
                steam("zeta", 2, Some(r"C:\S\zeta.exe")),
                steam("Alpha", 1, Some(r"C:\S\alpha.exe")),
            ],
            |_| true,
        );
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["Custom", "Alpha", "zeta"]);
        assert_eq!(entries[0].source, Source::Custom);
        assert_eq!(entries[0].last_played.as_deref(), Some("2026-11-30 20:00"));
        assert_eq!(entries[1].source, Source::Steam { appid: 1 });
    }

    #[test]
    fn a_launched_steam_game_is_listed_once_with_its_recent_data() {
        let entries = build_entries(
            &[recent("alpha", r"c:\s\ALPHA.exe", "2026-11-30 20:00")],
            &[steam("Alpha", 1, Some(r"C:\S\alpha.exe"))],
            |_| true,
        );
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Alpha");
        assert_eq!(entries[0].source, Source::Steam { appid: 1 });
        assert_eq!(entries[0].args, ["-x"]);
        assert!(entries[0].last_played.is_some());
    }

    #[test]
    fn missing_files_tools_and_the_session_app_are_left_out() {
        let entries = build_entries(
            &[recent("Gone", r"C:\gone.exe", "x")],
            &[
                steam("Redistributable", 3, None),
                steam(
                    "Spacewar",
                    crate::runner::NON_STEAM_SESSION_APPID,
                    Some(r"C:\S\sw.exe"),
                ),
            ],
            |p| p != Path::new(r"C:\gone.exe"),
        );
        assert!(entries.is_empty());
    }

    #[test]
    fn filters_and_search_combine() {
        let entries = build_entries(
            &[recent("Custom Racer", r"C:\Games\racer.exe", "t")],
            &[
                steam("Space Racer", 1, Some(r"C:\S\space.exe")),
                steam("Farm", 2, Some(r"C:\S\farm.exe")),
            ],
            |_| true,
        );
        let names = |f, q| {
            visible(&entries, f, q)
                .iter()
                .map(|e| e.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(Filter::All, "racer"), ["Custom Racer", "Space Racer"]);
        assert_eq!(names(Filter::Steam, " RACER "), ["Space Racer"]);
        assert_eq!(names(Filter::Recent, ""), ["Custom Racer"]);
        assert_eq!(names(Filter::Custom, ""), ["Custom Racer"]);
        assert_eq!(count(&entries, Filter::Steam), 2);
        assert_eq!(count(&entries, Filter::All), 3);
    }

    #[test]
    fn initials_take_the_first_letters_of_two_words() {
        assert_eq!(initials("Cosmic Couch Kart"), "CC");
        assert_eq!(initials("RetroArch"), "R");
        assert_eq!(initials("  sledge-party "), "SP");
        assert_eq!(initials("łódź Ąbc"), "ŁĄ");
        assert_eq!(initials(""), "");
    }

    #[test]
    fn tile_hue_is_stable_and_in_range() {
        let hue = tile_hue("Cosmic Couch Kart");
        assert_eq!(hue, tile_hue("Cosmic Couch Kart"));
        assert!((0.0..1.0).contains(&hue));
        assert_ne!(hue, tile_hue("Fjord Fishers"));
    }
}
