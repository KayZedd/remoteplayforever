//! The game library: recent games and installed Steam games merged into one list, and its page.

use super::{Shell, mono, muted_text};
use crate::config::{GameSettings, GuestControllerMode, LibrarySort, LibraryView, RecentGame};
use crate::i18n::tr;
use crate::runner::LaunchPlan;
use crate::session::{HostCommand, Presence};
use crate::steam::{Friend, SteamApp};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup, ButtonVariants};
use gpui_kit::component::input::{Input, NumberInput};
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
    /// Cover art (see `Shell::refresh_entries`); `None` draws a generated cover.
    pub cover: Option<PathBuf>,
    /// The executable's own icon, drawn on the generated cover.
    pub icon: Option<PathBuf>,
    /// Pinned to the top.
    pub favorite: bool,
    /// Minutes played, as far as Steam and this app know.
    pub play_minutes: u64,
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

pub(super) use crate::config::same_path;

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
            cover: None,
            icon: None,
            favorite: false,
            play_minutes: 0,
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
            cover: None,
            icon: None,
            favorite: false,
            play_minutes: 0,
        })
        .collect();
    rest.sort_by_key(|e| e.name.to_lowercase());
    entries.extend(rest);
    entries
}

/// Favorites first, then by `sort`. Stable: `Recent` keeps the order of `build_entries`.
pub fn sort_entries(entries: &mut [Entry], sort: LibrarySort) {
    match sort {
        LibrarySort::Recent => entries.sort_by_key(|e| !e.favorite),
        LibrarySort::Name => entries.sort_by_cached_key(|e| (!e.favorite, e.name.to_lowercase())),
        LibrarySort::PlayTime => entries.sort_by_cached_key(|e| {
            (
                !e.favorite,
                std::cmp::Reverse(e.play_minutes),
                e.name.to_lowercase(),
            )
        }),
    }
}

/// "12 h 5 min", "40 min"; `None` when never played.
pub fn play_time(minutes: u64) -> Option<String> {
    match minutes {
        0 => None,
        m if m < 60 => Some(format!("{m} min")),
        m if m % 60 == 0 => Some(format!("{} h", m / 60)),
        m => Some(format!("{} h {} min", m / 60, m % 60)),
    }
}

/// One past session as a line: when, how long, with whom.
pub fn session_line(record: &crate::config::SessionRecord) -> String {
    let when = crate::config::format_utc(record.started);
    let length = play_time(record.minutes).unwrap_or_else(|| "<1 min".into());
    let who = if record.guests.is_empty() {
        tr("no guests", "bez gości").to_string()
    } else {
        record
            .guests
            .iter()
            .map(|g| g.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!("{when} · {length} · {who}")
}

/// Guests of `record` who are Steam friends, so an invite can reach them again.
pub fn invitable(record: &crate::config::SessionRecord, friends: &[Friend]) -> Vec<(u64, String)> {
    record
        .guests
        .iter()
        .filter(|g| g.steam != 0 && friends.iter().any(|f| f.steam == g.steam))
        .map(|g| (g.steam, g.name.clone()))
        .collect()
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
    initials_tile(name, size, theme.radius)
}

fn initials_tile(name: &str, size: f32, radius: Pixels) -> Div {
    let hue = tile_hue(name);
    let bg = hsla(hue, 0.065, 0.21, 1.);
    let fg = hsla(hue, 0.11, 0.92, 1.);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(radius)
        .bg(bg)
        .text_color(fg)
        .font_semibold()
        .when(size >= 40., |d| d.text_base())
        .when(size < 40., |d| d.text_xs())
        .child(initials(name))
}

/// The list view's square: the executable's icon when there is one, else the initials tile.
fn entry_tile(entry: &Entry, size: f32, cx: &App) -> Div {
    let Some(icon) = entry.icon.clone() else {
        return game_tile(&entry.name, size, cx);
    };
    let theme = cx.theme();
    let (name, radius) = (entry.name.clone(), theme.radius);
    div().flex_none().size(px(size)).child(
        img(icon)
            .size_full()
            .object_fit(ObjectFit::Contain)
            .with_fallback(move || initials_tile(&name, size, radius).into_any_element()),
    )
}

/// Library orders, in button order.
const SORTS: [LibrarySort; 3] = [
    LibrarySort::Recent,
    LibrarySort::Name,
    LibrarySort::PlayTime,
];

fn sort_label(sort: LibrarySort) -> &'static str {
    match sort {
        LibrarySort::Recent => tr("Recent", "Ostatnie"),
        LibrarySort::Name => "A-Z",
        LibrarySort::PlayTime => tr("Most played", "Najdłużej grane"),
    }
}

/// Width of a grid card's cover; covers are 2:3 portrait like Steam's library art.
fn cover_width(viewport: f32) -> f32 {
    // Sidebar, inspector and content padding. Each tile has a 3px frame and 12px gutter.
    let available = (viewport - 196. - 340. - 40.).max(300.);
    let columns = ((available + 12.) / 138.).floor();
    ((available + 12.) / columns - 18.).floor().min(160.)
}

const VIEWS: [(LibraryView, IconName, &str); 2] = [
    (LibraryView::Grid, IconName::LayoutGrid, "Grid"),
    (LibraryView::List, IconName::List, "List"),
];

#[derive(Debug, PartialEq, Eq)]
enum Capture {
    Game,
    Desktop,
    WindowWithFallback(u32),
}

fn capture(plan: LaunchPlan, window_stream: bool, timeout: u32) -> Capture {
    if plan.desktop_stream(window_stream) {
        Capture::Desktop
    } else if plan == LaunchPlan::External && timeout > 0 {
        Capture::WindowWithFallback(timeout)
    } else {
        Capture::Game
    }
}

fn generated_cover(name: &str, icon: Option<PathBuf>, width: f32) -> Div {
    v_flex()
        .size_full()
        .relative()
        .justify_end()
        .p(px(width * 0.09))
        .child(
            img(super::icons::sleeve_path(name))
                .absolute()
                .inset_0()
                .size_full()
                .rounded(px(9.)),
        )
        .when_some(icon, |s, path| {
            s.child(
                img(path)
                    .absolute()
                    .top_2()
                    .left_2()
                    .size(px(width * 0.2))
                    .object_fit(ObjectFit::Contain),
            )
        })
        .child(
            div()
                .relative()
                .font_bold()
                .text_color(rgb(0xfafafa))
                .text_size(px(width * 0.17))
                .line_height(px(width * 0.2))
                .child(initials(name)),
        )
}

/// A game's 2:3 cover, `width` pixels wide: Steam's cached art, or a generated one.
fn cover(entry: &Entry, width: f32, cx: &App) -> Div {
    let theme = cx.theme();
    let name = entry.name.clone();
    let icon = entry.icon.clone();
    let art = match &entry.cover {
        Some(path) => img(path.clone())
            .rounded(px(9.))
            .size_full()
            .object_fit(ObjectFit::Cover)
            .with_fallback(move || generated_cover(&name, icon.clone(), width).into_any_element())
            .into_any_element(),
        None => generated_cover(&name, icon, width).into_any_element(),
    };
    div()
        .flex_none()
        .w(px(width))
        .h(px(width * 1.5))
        .overflow_hidden()
        .rounded(theme.radius * 1.5)
        .bg(theme.muted)
        .child(art)
}

/// A friend's Steam avatar, or their initials when Steam has not cached one.
fn avatar(friend: &Friend, cx: &App) -> Div {
    let theme = cx.theme();
    let tile = game_tile(&friend.name, 28., cx);
    let art = match &friend.avatar {
        Some(path) => {
            let name = friend.name.clone();
            let radius = theme.radius;
            img(path.clone())
                .size_full()
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || initials_tile(&name, 28., radius).into_any_element())
                .into_any_element()
        }
        None => return tile,
    };
    div()
        .flex_none()
        .size(px(28.))
        .overflow_hidden()
        .rounded(theme.radius)
        .child(art)
}

/// A label on the left and its value on the right, for the details list.
fn detail_row(label: &'static str, value: String, theme: &gpui_kit::component::Theme) -> Div {
    h_flex()
        .gap_3()
        .justify_between()
        .text_xs()
        .child(
            div()
                .flex_none()
                .text_color(theme.muted_foreground)
                .child(label),
        )
        .child(div().min_w_0().truncate().child(value))
}

pub fn count(entries: &[Entry], filter: Filter) -> usize {
    entries.iter().filter(|e| filter.matches(e)).count()
}

pub fn controller_mode_name(mode: GuestControllerMode) -> &'static str {
    match mode {
        GuestControllerMode::Auto => "Auto",
        GuestControllerMode::Enabled => tr("On", "Wł."),
        GuestControllerMode::Disabled => tr("Off", "Wył."),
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
            .child(self.render_game_list(window, cx))
            .child(self.render_launch_panel(window, cx))
    }

    fn render_game_list(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entries = &self.entries;
        let query = self.search_input.read(cx).value();
        let shown = visible(entries, self.filter, &query);
        let selected = self.selected_path(cx);
        let session_active = self.session_active();
        let filter = self.filter;
        let view = self.config.library_view;

        let views = ButtonGroup::new("library-view")
            .outline()
            .children(VIEWS.iter().map(|(v, icon, tip)| {
                Button::new(("view", *v as usize))
                    .icon(*icon)
                    .tooltip(tr(
                        tip,
                        if *v == LibraryView::Grid {
                            "Siatka"
                        } else {
                            "Lista"
                        },
                    ))
                    .selected(*v == view)
            }))
            .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                if let Some(ix) = picked.first() {
                    this.config.library_view = VIEWS[*ix].0;
                    this.save_config();
                    cx.notify();
                }
            }));

        let sort = self.config.library_sort;
        let sorts = h_flex().gap_3().children(SORTS.map(|order| {
            let selected = order == sort;
            let ink = cx.theme().foreground;
            v_flex()
                .child(
                    Button::new(("sort", order as usize))
                        .ghost()
                        .small()
                        .label(sort_label(order))
                        .text_color(if selected {
                            ink
                        } else {
                            cx.theme().muted_foreground
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if this.config.library_sort != order {
                                this.config.library_sort = order;
                                this.save_config();
                                this.refresh_entries();
                                this.library_scroll.set_offset(point(px(0.), px(0.)));
                                cx.notify();
                            }
                        })),
                )
                .child(div().mt_1().h(px(2.)).rounded_full().bg(ink).with_spring(
                    ("sort-line", order as usize),
                    super::glide(if selected { 1. } else { 0. }),
                    |line, t| line.opacity(t).mx(px((1. - t) * 9.)),
                ))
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
                "No games yet. Add one with the button above, or drop its .exe on this window.",
                "Brak gier. Dodaj grę przyciskiem powyżej albo upuść jej plik .exe na okno.",
            )
        };

        let card_width = cover_width(window.viewport_size().width.into());
        let items: Vec<AnyElement> = shown
            .iter()
            .enumerate()
            .map(|(ix, entry)| {
                let is_selected = selected
                    .as_deref()
                    .is_some_and(|p| same_path(p, &entry.path));
                match view {
                    LibraryView::Grid => self
                        .render_card(ix, entry, is_selected, card_width, cx)
                        .into_any_element(),
                    LibraryView::List => self
                        .render_row(
                            ix,
                            entry,
                            is_selected,
                            session_active,
                            window.viewport_size().width >= px(1050.),
                            cx,
                        )
                        .into_any_element(),
                }
            })
            .collect();
        let empty = items.is_empty();

        // Cards and rows are the scroll area's own children, so the scroll handle knows where
        // each one is: keyboard moves scroll to them and read how many fit in a row.
        let body = div()
            .id("library-items")
            .track_scroll(&self.library_scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_4()
            .pb_4();
        let body = if empty {
            body.child(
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
        } else {
            match view {
                LibraryView::Grid => body
                    .flex()
                    .flex_wrap()
                    .content_start()
                    .gap_x(px(12.))
                    .gap_y_4()
                    .px(px(20.))
                    .pt_1()
                    .children(items),
                LibraryView::List => body.flex().flex_col().gap_1().children(items),
            }
        };

        let title = if filter == Filter::All {
            tr("Library", "Biblioteka")
        } else {
            filter.label()
        };
        let collection =
            (filter as usize * VIEWS.len() + view as usize) * SORTS.len() + sort as usize;
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(
                v_flex()
                    .gap_3()
                    .px(px(20.))
                    .pt_5()
                    .pb_4()
                    .child(
                        h_flex().justify_between().gap_3()
                            .child(
                                h_flex().gap_3()
                                    .child(super::heading(title))
                                    .child(mono(shown.len().to_string(), cx).text_color(cx.theme().muted_foreground)),
                            )
                            .child(views),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div().flex_1().child(
                                    Input::new(&self.search_input).cleanable(true).prefix(
                                        Icon::new(IconName::Search)
                                            .small()
                                            .text_color(cx.theme().muted_foreground),
                                    ),
                                ),
                            )
                            .child(
                                Button::new("reload-library")
                                    .outline()
                                    .icon(IconName::RefreshCw)
                                    .tooltip(tr(
                                        "Refresh the library (F5): new Steam games, covers, play time",
                                        "Odśwież bibliotekę (F5): nowe gry Steam, okładki, czas gry",
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.reload_library(cx);
                                    })),
                            )
                            .child(
                                Button::new("add-game")
                                    .outline()
                                    .icon(IconName::Plus)
                                    .label(tr("Add game", "Dodaj grę"))
                                    .tooltip(tr(
                                        "Pick a game's .exe. You can also drop it on the window.",
                                        "Wskaż plik .exe gry. Możesz też upuścić go na okno.",
                                    ))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.browse(window, cx);
                                    })),
                            ),
                    )
                    .child(sorts),
            )
            .child(body.relative().with_animation(
                ("collection", collection),
                Animation::new(std::time::Duration::from_millis(210)).with_easing(ease_out_quint()),
                |body, t| body.top(px(6. * (1. - t))).opacity(t),
            ))
    }

    /// A cover card in the grid. Click selects, double click launches.
    fn render_card(
        &self,
        ix: usize,
        entry: &Entry,
        is_selected: bool,
        card_width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let ring = if is_selected {
            theme.ring
        } else {
            theme.transparent
        };
        let hovered = self.hovered_card == Some(ix);
        let path = entry.path.clone();
        let args = entry.args.join(" ");

        v_flex()
            .id(("game-card", ix))
            .flex_none()
            .w(px(card_width + 6.))
            .gap_1()
            .cursor_pointer()
            .child(
                div()
                    .p(px(1.))
                    .rounded(px(12.))
                    .border_2()
                    .border_color(ring)
                    .relative()
                    .child(cover(entry, card_width, cx))
                    .when(entry.favorite, |this| {
                        this.child(
                            div()
                                .absolute()
                                .top(px(6.))
                                .right(px(6.))
                                .p(px(3.))
                                .rounded_full()
                                .bg(hsla(0., 0., 0., 0.55))
                                .child(
                                    Icon::new(IconName::StarFill)
                                        .xsmall()
                                        .text_color(theme.warning),
                                ),
                        )
                    })
                    .with_spring(
                        ("lift", ix),
                        super::glide(if hovered { 1. } else { 0. }),
                        move |d, t| {
                            d.bottom(px(t * 3.))
                                .when(!is_selected, |d| d.border_color(hsla(0., 0., 1., t * 0.36)))
                        },
                    ),
            )
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over || this.hovered_card == Some(ix) {
                    this.hovered_card = over.then_some(ix);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .px_1()
                    .text_sm()
                    .font_medium()
                    .truncate()
                    .when(is_selected, |d| d.font_semibold().text_color(theme.primary))
                    .when(!is_selected, |d| {
                        d.text_color(theme.foreground.opacity(0.82))
                    })
                    .child(entry.name.clone()),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.select_game(&path, &args, window, cx);
                if event.click_count() >= 2 && !this.session_active() {
                    this.launch_from_inputs(cx);
                }
            }))
    }

    fn render_row(
        &self,
        ix: usize,
        entry: &Entry,
        is_selected: bool,
        session_active: bool,
        wide: bool,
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
            .bg(theme.secondary)
            .border_color(theme.border)
            .cursor_pointer()
            .hover(|s| s.bg(theme.list_hover))
            .when(is_selected, |s| {
                s.bg(theme.list_active)
                    .border_color(theme.list_active_border)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.select_game(&path, &args, window, cx);
            }))
            .child(entry_tile(entry, 32., cx))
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
                            .when(entry.favorite, |this| {
                                this.child(
                                    Icon::new(IconName::StarFill)
                                        .xsmall()
                                        .text_color(theme.warning),
                                )
                            })
                            .when(wide, |r| r.child(tag)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(theme.muted_foreground)
                            .child(mono(detail, cx)),
                    ),
            )
            .when_some(entry.last_played.as_ref().filter(|_| wide), |this, when| {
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
                                    this.save_config();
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

    /// The right column: the selected game's details, or the form for a game picked by path.
    fn render_launch_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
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

        let (plan_color, plan_icon, plan_text): (Hsla, IconName, String) = if has_selected {
            match capture(
                self.plan_for(&path),
                crate::runner::window_stream_wanted(self.config.window_stream),
                self.config.window_bind_timeout_secs,
            ) {
                Capture::Game => (
                    theme.muted_foreground,
                    IconName::Monitor,
                    tr("Guests see the game window.", "Goście widzą okno gry.").into(),
                ),
                Capture::WindowWithFallback(secs) => (
                    theme.warning, IconName::Monitor,
                    tr(&format!("If Steam misses the game window, guests see your desktop after {secs} s."),
                       &format!("Jeśli Steam nie wykryje okna gry, po {secs} s goście zobaczą cały pulpit.")).to_string(),
                ),
                Capture::Desktop => (
                    theme.warning,
                    IconName::Monitor,
                    tr(
                        "Guests see your entire desktop. Close private windows before starting.",
                        "Goście widzą cały pulpit. Zamknij prywatne okna przed startem.",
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
                    "Pick a game in the library, add one by its .exe, or drop the file on this window.",
                    "Wybierz grę z biblioteki, dodaj ją przez plik .exe albo upuść go na okno.",
                )
                .to_string(),
            )
        };
        let plan = h_flex()
            .p_3()
            .rounded(theme.radius)
            .bg(plan_color.opacity(0.09))
            .gap_2()
            .items_start()
            .text_xs()
            .text_color(theme.foreground)
            .child(
                Icon::new(plan_icon)
                    .text_color(plan_color)
                    .xsmall()
                    .mt(px(2.)),
            )
            .child(div().flex_1().min_w_0().child(plan_text));

        let mode = self.config.controller_mode(&path);
        let auto_caption = match mode {
            GuestControllerMode::Auto if has_selected => {
                Some(if self.config.resolve_controller_allowed(&path) {
                    tr(
                        "Controller enabled for this game",
                        "Kontroler włączony dla tej gry",
                    )
                } else {
                    tr(
                        "Controller disabled for this game",
                        "Kontroler wyłączony dla tej gry",
                    )
                })
            }
            GuestControllerMode::Auto => Some(tr("Detected per game", "Wykrywany dla gry")),
            GuestControllerMode::Enabled => None,
            GuestControllerMode::Disabled => Some(tr(
                "Guests use keyboard and mouse only",
                "Goście używają tylko klawiatury i myszy",
            )),
        };
        let controller = if has_selected {
            self.sync_game_bitrate(&path, window, cx);
            let game = self.config.game(&path).cloned().unwrap_or_default();
            let global = &self.config;
            let on_off = |default: bool| {
                vec![
                    default_label(if default {
                        tr("On", "Wł.")
                    } else {
                        tr("Off", "Wył.")
                    }),
                    tr("On", "Wł.").into(),
                    tr("Off", "Wył.").into(),
                ]
            };
            let mut controller_labels = vec![default_label(controller_mode_name(
                global.guest_controller_mode,
            ))];
            controller_labels.extend(
                CONTROLLER_MODES
                    .iter()
                    .map(|m| controller_mode_name(*m).into()),
            );
            let default_bitrate = match global.stream_bitrate_mbps {
                0 => tr("Default (Steam)", "Domyślnie (Steam)").to_string(),
                mbps => format!("{} ({mbps})", tr("Default", "Domyślnie")),
            };
            v_flex()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .child(tr("Guest controls", "Sterowanie gości")),
                )
                .child(game_row(
                    IconName::Keyboard,
                    tr("Keyboard", "Klawiatura"),
                    self.game_segments(
                        "game-keyboard",
                        &path,
                        on_off(global.guest_keyboard),
                        bool_index(game.keyboard),
                        |g, ix| g.keyboard = bool_choice(ix),
                        cx,
                    ),
                    &theme,
                ))
                .child(game_row(
                    IconName::Mouse,
                    tr("Mouse", "Mysz"),
                    self.game_segments(
                        "game-mouse",
                        &path,
                        on_off(global.guest_mouse),
                        bool_index(game.mouse),
                        |g, ix| g.mouse = bool_choice(ix),
                        cx,
                    ),
                    &theme,
                ))
                .child(game_row(
                    IconName::Gamepad2,
                    tr("Controller", "Kontroler"),
                    self.game_segments(
                        "game-controller",
                        &path,
                        controller_labels,
                        controller_index(game.controller),
                        |g, ix| g.controller = controller_choice(ix),
                        cx,
                    ),
                    &theme,
                ))
                .when_some(auto_caption, |this, caption| {
                    this.child(muted_text(caption, cx).text_xs().self_end())
                })
                .child(game_row(
                    IconName::Radio,
                    tr("Bitrate", "Bitrate"),
                    div().w(px(156.)).child(
                        NumberInput::new(&self.game_bitrate_input)
                            .small()
                            .placeholder(default_bitrate)
                            .suffix(muted_text("Mbps", cx).text_xs()),
                    ),
                    &theme,
                ))
                .into_any_element()
        } else {
            field(tr("Guest controller", "Kontroler dla gości"), &theme)
                .child(self.controller_segments("launch-controller", cx))
                .when_some(auto_caption, |this, caption| {
                    this.child(muted_text(caption, cx).text_xs())
                })
                .into_any_element()
        };
        let args_text = crate::config::normalize_args(&self.args_input.read(cx).value());
        let profiles = self
            .config
            .game(&path)
            .map(|g| g.arg_profiles.clone())
            .unwrap_or_default();
        let can_save = has_selected && !args_text.is_empty() && !profiles.contains(&args_text);
        let save_path = path.clone();
        let profile_chips = profiles.into_iter().enumerate().map(|(ix, line)| {
            let active = line == args_text;
            let (pick, remove, remove_path) = (line.clone(), line.clone(), path.clone());
            h_flex()
                .id(("profile", ix))
                .gap_1()
                .max_w_full()
                .pl_2()
                .pr_0p5()
                .py_0p5()
                .rounded(theme.radius)
                .border_1()
                .border_color(if active { theme.ring } else { theme.border })
                .when(active, |this| this.bg(theme.list_active))
                .cursor_pointer()
                .hover(|s| s.bg(theme.list_hover))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.args_input
                        .update(cx, |s, cx| s.set_value(pick.clone(), window, cx));
                    cx.notify();
                }))
                .child(div().min_w_0().truncate().text_xs().child(mono(line, cx)))
                .child(
                    Button::new(("profile-remove", ix))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip(tr("Forget this profile", "Usuń ten profil"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.config.remove_profile(&remove_path, &remove);
                            this.save_config();
                            cx.notify();
                        })),
                )
        });
        let arguments = field(tr("Arguments", "Argumenty"), &theme)
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.args_input)))
                    .child(
                        Button::new("profile-save")
                            .outline()
                            .icon(IconName::Plus)
                            .tooltip(tr(
                                "Save these arguments as a profile of this game",
                                "Zapisz te argumenty jako profil tej gry",
                            ))
                            .disabled(!can_save)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let args = this.args_input.read(cx).value().to_string();
                                if this.config.save_profile(&save_path, &args) {
                                    this.save_config();
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(h_flex().gap_1().flex_wrap().children(profile_chips));

        let launch = v_flex()
            .gap_2()
            .child(
                Button::new("launch")
                    .primary()
                    .large()
                    .h(px(42.))
                    .w_full()
                    .icon(IconName::Play)
                    .label(tr("Start shared session", "Rozpocznij wspólną sesję"))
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
            });

        let shortcut_path = path.clone();
        let shortcut = Button::new("shortcut")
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
            }));

        let invites = self.render_invites(cx);
        let panel = v_flex()
            .id("launch-panel")
            .flex_none()
            .w(px(340.))
            .bg(theme.sidebar)
            .h_full()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(theme.border)
            .px_5()
            .py_5()
            .gap_5();

        match entry {
            Some(entry) => {
                let (source_tag, source_text) = match entry.source {
                    Source::Steam { appid } => (
                        Tag::secondary().small().child("Steam"),
                        format!("Steam, AppID {appid}"),
                    ),
                    Source::Custom => (
                        Tag::secondary().small().child(tr("Other", "Inne")),
                        tr("Added by path", "Dodana przez ścieżkę").to_string(),
                    ),
                };
                let last_played = entry.last_played.as_ref().map_or_else(
                    || tr("Never from this app", "Jeszcze nie z tej aplikacji").to_string(),
                    |when| format!("{when} UTC"),
                );
                let picked_cover = self
                    .config
                    .game(&entry.path)
                    .is_some_and(|g| g.cover.is_some());
                let pick_path = entry.path.clone();
                let favorite_path = entry.path.clone();
                let reset_path = entry.path.clone();
                let cover_buttons = h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        Button::new("favorite")
                            .ghost()
                            .small()
                            .icon(if entry.favorite {
                                IconName::StarFill
                            } else {
                                IconName::Star
                            })
                            .tooltip(if entry.favorite {
                                tr("Unpin", "Odepnij")
                            } else {
                                tr("Pin to top", "Przypnij")
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.toggle_favorite(&favorite_path, cx);
                            })),
                    )
                    .child(
                        Button::new("pick-cover")
                            .ghost()
                            .small()
                            .icon(IconName::Palette)
                            .tooltip(tr("Change cover", "Zmień okładkę"))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.pick_cover(&pick_path, window, cx);
                            })),
                    )
                    .when(picked_cover, |this| {
                        this.child(
                            Button::new("reset-cover")
                                .ghost()
                                .xsmall()
                                .label(tr("Automatic", "Automatyczna"))
                                .tooltip(tr(
                                    "Use the Steam artwork or the game's icon again.",
                                    "Wróć do grafiki ze Steam albo ikony gry.",
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.reset_cover(&reset_path, cx);
                                })),
                        )
                    });
                let details = v_flex()
                    .p_3()
                    .rounded(theme.radius)
                    .bg(theme.muted)
                    .gap_2()
                    .child(detail_row(tr("Source", "Źródło"), source_text, &theme))
                    .child(detail_row(
                        tr("Last played", "Ostatnio grana"),
                        last_played,
                        &theme,
                    ))
                    .when_some(play_time(entry.play_minutes), |this, time| {
                        this.child(detail_row(tr("Played", "Czas gry"), time, &theme))
                    })
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr("Executable", "Plik gry")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .child(mono(entry.path.display().to_string(), cx)),
                            ),
                    );

                panel
                    .child(super::reveal(
                        SharedString::from(entry.path.display().to_string()),
                        h_flex()
                            .gap_4()
                            .items_center()
                            .child(cover(&entry, 94., cx))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_size(px(21.))
                                            .line_height(px(25.))
                                            .font_bold()
                                            .line_clamp(3)
                                            .child(entry.name.clone()),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(source_tag)
                                            .when_some(play_time(entry.play_minutes), |r, time| {
                                                r.child(muted_text(time, cx).text_xs())
                                            }),
                                    )
                                    .child(cover_buttons),
                            ),
                        0,
                    ))
                    .when(!session_active, |panel| {
                        panel.child(super::reveal("launch-action", launch, 45))
                    })
                    .children(invites)
                    .child(plan)
                    .child(controller)
                    .children(self.render_history(&entry.path, session_active, cx))
                    .child(
                        Button::new("details")
                            .ghost()
                            .small()
                            .icon(if self.details_open {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            })
                            .label(tr(
                                "Game details and arguments",
                                "Szczegóły gry i argumenty",
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.details_open = !this.details_open;
                                cx.notify();
                            })),
                    )
                    .when(self.details_open, |panel| {
                        panel.child(super::reveal(
                            "details-content",
                            v_flex()
                                .gap_3()
                                .child(details)
                                .child(arguments)
                                .child(shortcut),
                            0,
                        ))
                    })
            }
            None => {
                let title = if has_selected {
                    path.file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default()
                } else {
                    tr("Launch a game", "Uruchom grę").to_string()
                };
                panel
                    .child(
                        h_flex()
                            .gap_2()
                            .text_color(theme.primary)
                            .child(Icon::new(IconName::Gamepad2))
                            .child(div().text_lg().font_semibold().truncate().child(title)),
                    )
                    .child(plan)
                    .children(invites)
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
                    .child(arguments)
                    .child(controller)
                    .child(launch)
                    .child(shortcut)
            }
        }
    }

    /// Steam friends to invite into the running session, and Steam's own invite window.
    /// `None` until the session is ready.
    fn render_invites(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self
            .session
            .as_ref()
            .filter(|s| s.view.ready && !s.view.finished)?;
        let theme = cx.theme();
        let query = self.friend_search.read(cx).value().trim().to_lowercase();
        let shown: Vec<&Friend> = self
            .friends
            .iter()
            .filter(|f| query.is_empty() || f.name.to_lowercase().contains(&query))
            .collect();

        let rows = shown.iter().enumerate().map(|(ix, friend)| {
            let invited = session.view.invited.contains(&friend.steam);
            let steam = friend.steam;
            let presence = friend.presence.map(|p| {
                let (color, text) = presence_label(p, &self.steam_apps, theme);
                h_flex()
                    .gap_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(div().size_1p5().flex_none().rounded_full().bg(color))
                    .child(div().min_w_0().truncate().child(text))
            });
            let offline = friend.presence == Some(Presence::Offline);
            h_flex()
                .gap_2()
                .py_1()
                .when(offline, |this| this.opacity(0.55))
                .child(avatar(friend, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_sm().truncate().child(friend.name.clone()))
                        .children(presence),
                )
                .child(
                    if invited {
                        Button::new(("invited", ix))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Check)
                            .label(tr("Invited", "Zaproszony"))
                            .tooltip(tr("Invite again", "Zaproś ponownie"))
                    } else {
                        Button::new(("invite", ix))
                            .outline()
                            .xsmall()
                            .icon(IconName::Send)
                            .label(tr("Invite", "Zaproś"))
                    }
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(s) = this.session.as_mut() {
                            s.launch.send(HostCommand::Invite(steam));
                            s.view.status =
                                tr("Sending the invite...", "Wysyłanie zaproszenia...").into();
                        }
                        cx.notify();
                    })),
                )
        });

        let list = if self.friends.is_empty() {
            muted_text(
                tr(
                    "No Steam friends found on this computer. Use Steam's invite window or the guest link below.",
                    "Nie znaleziono znajomych ze Steam na tym komputerze. Użyj okna zaproszeń Steam albo linku poniżej.",
                ),
                cx,
            )
            .text_xs()
            .into_any_element()
        } else {
            v_flex()
                .gap_2()
                .when(self.friends.len() > 6, |this| {
                    this.child(
                        Input::new(&self.friend_search)
                            .small()
                            .cleanable(true)
                            .prefix(
                                Icon::new(IconName::Search)
                                    .xsmall()
                                    .text_color(theme.muted_foreground),
                            ),
                    )
                })
                .child(
                    v_flex()
                        .id("friend-list")
                        .max_h(px(232.))
                        .overflow_y_scroll()
                        .children(rows),
                )
                .into_any_element()
        };

        Some(
            v_flex()
                .gap_2()
                .p_3()
                .rounded(theme.radius * 2.)
                .border_1()
                .border_color(theme.border)
                .bg(theme.sidebar)
                .child(
                    h_flex()
                        .gap_2()
                        .child(Icon::new(IconName::Users).small())
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .font_medium()
                                .child(tr("Invite Steam friends", "Zaproś znajomych ze Steam")),
                        )
                        .child(
                            Button::new("steam-invite-ui")
                                .ghost()
                                .xsmall()
                                .icon(IconName::ExternalLink)
                                .label(tr("Steam window", "Okno Steam"))
                                .tooltip(tr(
                                    "Open Steam's own Remote Play Together invite window over the game",
                                    "Otwórz okno zaproszeń Remote Play Together ze Steam nad grą",
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(s) = this.session.as_mut() {
                                        s.launch.send(HostCommand::ShowInviteUi);
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .child(list)
                .into_any_element(),
        )
    }

    /// The game's last sessions and, when its last guests are friends, "Play again with them".
    fn render_history(
        &self,
        path: &Path,
        session_active: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let sessions: Vec<_> = self.config.sessions_of(path).take(3).cloned().collect();
        let last = sessions.first()?;
        let invite = invitable(last, &self.friends);
        let theme = cx.theme();
        let again = (!invite.is_empty()).then(|| {
            let names = invite.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(", ");
            let ids: Vec<u64> = invite.iter().map(|(id, _)| *id).collect();
            let path = path.to_path_buf();
            Button::new("play-again")
                .outline()
                .small()
                .icon(IconName::Play)
                .label(format!("{} {names}", tr("Play again with", "Zagraj ponownie z")))
                .tooltip(tr(
                    "Launches the game and sends each of them a Steam invite once the session is live.",
                    "Uruchamia grę i wysyła każdemu zaproszenie Steam, gdy sesja wystartuje.",
                ))
                .disabled(session_active || !self.game_exists(&path))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.play_again(&path, ids.clone(), cx);
                }))
        });
        Some(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(tr("Sessions", "Sesje")),
                )
                .children(
                    sessions
                        .iter()
                        .map(|r| div().text_xs().truncate().child(session_line(r))),
                )
                .children(again.map(|b| div().pt_1().child(b))),
        )
    }

    /// Show the selected game's own bitrate in its field when the selection changed.
    fn sync_game_bitrate(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .game_bitrate_path
            .as_deref()
            .is_some_and(|p| same_path(p, path))
        {
            return;
        }
        self.game_bitrate_path = Some(path.to_path_buf());
        let text = self
            .config
            .game(path)
            .and_then(|g| g.bitrate_mbps)
            .map(|m| m.to_string())
            .unwrap_or_default();
        self.game_bitrate_input
            .update(cx, |s, cx| s.set_value(text, window, cx));
    }

    /// One choice per button for a setting of the game at `path`; the first follows the global one.
    fn game_segments(
        &self,
        id: &'static str,
        path: &Path,
        labels: Vec<SharedString>,
        selected: usize,
        apply: fn(&mut GameSettings, usize),
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let path = path.to_path_buf();
        ButtonGroup::new(id)
            .outline()
            .small()
            .children(labels.into_iter().enumerate().map(|(ix, label)| {
                Button::new((id, ix))
                    .label(label)
                    .when(ix == 0, |b| {
                        b.tooltip(tr(
                            "Use the default from Settings",
                            "Użyj wartości z ustawień",
                        ))
                    })
                    .selected(ix == selected)
            }))
            .on_click(cx.listener(move |this, picked: &Vec<usize>, _, cx| {
                if let Some(ix) = picked.first() {
                    this.config.edit_game(&path, |g| apply(g, *ix));
                    this.save_config();
                    cx.notify();
                }
            }))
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

/// "Default (x)": the choice that follows the global setting.
fn default_label(global: &str) -> SharedString {
    format!("{} · {global}", tr("Def.", "Dom.")).into()
}

/// Button index of an on/off override: default, on, off.
fn bool_index(value: Option<bool>) -> usize {
    match value {
        None => 0,
        Some(true) => 1,
        Some(false) => 2,
    }
}

fn bool_choice(ix: usize) -> Option<bool> {
    match ix {
        1 => Some(true),
        2 => Some(false),
        _ => None,
    }
}

/// Button index of a controller override: default, then `CONTROLLER_MODES`.
fn controller_index(value: Option<GuestControllerMode>) -> usize {
    value.map_or(0, |m| {
        1 + CONTROLLER_MODES.iter().position(|c| *c == m).unwrap_or(0)
    })
}

fn controller_choice(ix: usize) -> Option<GuestControllerMode> {
    ix.checked_sub(1)
        .and_then(|i| CONTROLLER_MODES.get(i).copied())
}

/// A per-game setting: label on the left, its control on the right.
fn game_row(
    icon: IconName,
    label: &'static str,
    control: impl IntoElement,
    theme: &gpui_kit::component::Theme,
) -> impl IntoElement {
    h_flex()
        .justify_between()
        .gap_2()
        .flex_wrap()
        .child(
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(Icon::new(icon).small())
                .child(label),
        )
        .child(control)
}

/// Dot colour and text for a friend's presence; a game the host has installed is named.
fn presence_label(
    presence: Presence,
    apps: &[SteamApp],
    theme: &gpui_kit::component::Theme,
) -> (Hsla, String) {
    match presence {
        Presence::InGame(appid) => {
            let game = apps
                .iter()
                .find(|a| appid != 0 && a.appid == appid)
                .map(|a| a.name.clone());
            let text = match game {
                Some(name) => format!("{}: {name}", tr("Playing", "Gra w")),
                None => tr("In a game", "W grze").to_string(),
            };
            (theme.success, text)
        }
        Presence::Online => (theme.info, tr("Online", "Dostępny").to_string()),
        Presence::Away => (theme.warning, tr("Away", "Zaraz wracam").to_string()),
        Presence::Offline => (
            theme.muted_foreground,
            tr(
                "Offline (the invite waits in chat)",
                "Niedostępny (zaproszenie czeka na czacie)",
            )
            .to_string(),
        ),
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

    fn named(name: &str, favorite: bool, play_minutes: u64) -> Entry {
        Entry {
            name: name.into(),
            path: PathBuf::from(format!("{name}.exe")),
            source: Source::Custom,
            args: Vec::new(),
            last_played: None,
            cover: None,
            icon: None,
            favorite,
            play_minutes,
        }
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn preview_matches_the_capture_mode_and_timeout() {
        let steam = LaunchPlan::SteamApp { appid: 1 };
        assert_eq!(capture(steam, false, 45), Capture::Game);
        assert_eq!(capture(steam, true, 45), Capture::Game);
        assert_eq!(capture(LaunchPlan::External, false, 0), Capture::Desktop);
        assert_eq!(capture(LaunchPlan::External, true, 0), Capture::Game);
        assert_eq!(
            capture(LaunchPlan::External, true, 72),
            Capture::WindowWithFallback(72)
        );
    }

    #[test]
    fn responsive_grid_fits_the_content_area() {
        for viewport in 900..=3840 {
            let width = cover_width(viewport as f32);
            let available = viewport as f32 - 576.;
            let columns = ((available + 12.) / (width + 18.)).floor();
            assert!(columns >= 2. && (120. ..=160.).contains(&width));
            assert!(columns * (width + 18.) - 12. <= available);
        }
    }

    #[test]
    fn favorites_lead_every_order() {
        let base = vec![
            named("delta", false, 5),
            named("Alpha", false, 0),
            named("charlie", true, 1),
            named("bravo", false, 90),
            named("echo", true, 30),
        ];
        let mut e = base.clone();
        sort_entries(&mut e, LibrarySort::Recent);
        assert_eq!(names(&e), ["charlie", "echo", "delta", "Alpha", "bravo"]);
        let mut e = base.clone();
        sort_entries(&mut e, LibrarySort::Name);
        assert_eq!(names(&e), ["charlie", "echo", "Alpha", "bravo", "delta"]);
        let mut e = base;
        sort_entries(&mut e, LibrarySort::PlayTime);
        assert_eq!(names(&e), ["echo", "charlie", "bravo", "delta", "Alpha"]);
    }

    #[test]
    fn past_sessions_read_as_one_line_and_only_friends_are_reinvited() {
        use crate::config::{SessionGuest, SessionRecord};
        let guest = |steam, name: &str| SessionGuest {
            steam,
            name: name.into(),
        };
        let record = SessionRecord {
            started: 1_735_689_540,
            minutes: 80,
            guests: vec![guest(7, "Ania"), guest(0, "Player 2"), guest(9, "Stranger")],
            ..SessionRecord::default()
        };
        assert_eq!(
            session_line(&record),
            "2024-12-31 23:59 · 1 h 20 min · Ania, Player 2, Stranger"
        );
        let alone = SessionRecord {
            started: 0,
            ..SessionRecord::default()
        };
        assert_eq!(
            session_line(&alone),
            "1970-01-01 00:00 · <1 min · no guests"
        );

        let friend = |steam, name: &str| Friend {
            steam,
            name: name.into(),
            avatar: None,
            presence: None,
        };
        let friends = [friend(7, "Ania"), friend(0, "nobody")];
        assert_eq!(invitable(&record, &friends), [(7, "Ania".to_string())]);
    }

    #[test]
    fn play_time_reads_naturally() {
        assert_eq!(play_time(0), None);
        assert_eq!(play_time(45).as_deref(), Some("45 min"));
        assert_eq!(play_time(120).as_deref(), Some("2 h"));
        assert_eq!(play_time(725).as_deref(), Some("12 h 5 min"));
    }

    #[test]
    fn override_buttons_map_both_ways() {
        for value in [None, Some(true), Some(false)] {
            assert_eq!(bool_choice(bool_index(value)), value);
        }
        for value in [None]
            .into_iter()
            .chain(CONTROLLER_MODES.iter().copied().map(Some))
        {
            assert_eq!(controller_choice(controller_index(value)), value);
        }
        assert_eq!(controller_choice(99), None);
    }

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
