//! The settings page and the parsing of its number fields.

use super::{Shell, mono, muted_text};
use crate::config::{Config, StreamQuality};
use crate::i18n::{Language, tr};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonGroup};
use gpui_kit::component::input::{Input, NumberInput};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Selectable, Sizable, StyledExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub const MAX_BITRATE_MBPS: u32 = 250;

/// Bitrate field text as Mbps, clamped to the supported range; `None` for non-numbers.
pub fn parse_bitrate(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    text.parse::<u64>()
        .ok()
        .map(|v| v.min(MAX_BITRATE_MBPS as u64) as u32)
}

/// A game's bitrate field: empty follows the global setting (`Some(None)`),
/// digits set its own value, anything else is ignored (`None`).
pub fn parse_game_bitrate(text: &str) -> Option<Option<u32>> {
    if text.trim().is_empty() {
        Some(None)
    } else if digits_only(text.trim()) {
        parse_bitrate(text).map(Some)
    } else {
        None
    }
}

/// Port field text as a nonzero port; `None` when empty, zero or out of range.
pub fn parse_port(text: &str) -> Option<u16> {
    text.trim().parse::<u16>().ok().filter(|p| *p != 0)
}

/// Digits only, so the number fields reject letters as they are typed.
pub fn digits_only(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_digit())
}

fn section(icon: IconName, title: &'static str, cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .flex_none()
        .bg(theme.sidebar)
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .gap_3()
                .px_5()
                .py_3()
                .border_b_1()
                .border_color(theme.border)
                .font_semibold()
                .child(Icon::new(icon).small().text_color(theme.muted_foreground))
                .child(title),
        )
}

/// A setting row: label and help text on the left, control on the right.
/// How window-only streaming works and where it stops, shown behind the "?" next to its switch.
/// Kept in step with docs/STEAM_INTERNALS.md.
const WINDOW_STREAM_DETAILS_EN: &str = "The game starts with Steam's overlay as Spacewar (AppID 480) and the Remote Play group is made for the same id, so Steam captures that game's window instead of the desktop.\n\n\
         Guests see the game named Spacewar.\n\
         The game must draw with DirectX, OpenGL or Vulkan; anti-cheat that blocks the overlay stops it.\n\
         While the game is minimized, guests see Steam's placeholder picture.\n\
         Steam games always stream only their window; this switch does not change them.";
const WINDOW_STREAM_DETAILS_PL: &str = "Gra startuje z nakładką Steama jako Spacewar (AppID 480), a grupa Remote Play powstaje dla tego samego ID, więc Steam przechwytuje okno tej gry zamiast pulpitu.\n\n\
         Goście widzą nazwę gry Spacewar.\n\
         Gra musi rysować przez DirectX, OpenGL albo Vulkan; anty-cheat blokujący nakładkę to uniemożliwia.\n\
         Gdy gra jest zminimalizowana, goście widzą planszę zastępczą Steama.\n\
         Gry ze Steama zawsze udostępniają tylko swoje okno; ten przełącznik ich nie zmienia.";

fn row(
    label: &'static str,
    help: Option<&'static str>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    row_with_details(label, help, None, control, cx)
}

/// A "?" after a setting's label that shows `text` on hover: room for how a setting works
/// without making the row itself long.
fn details_mark(id: &'static str, text: &'static str, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    div()
        .id(id)
        .flex_none()
        .size(px(20.))
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.muted_foreground)
        .hover(|style| style.text_color(theme.foreground))
        .cursor_default()
        .child(Icon::new(IconName::CircleQuestionMark).with_size(px(18.)))
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(text).build(window, cx)
        })
}

fn row_with_details(
    label: &'static str,
    help: Option<&'static str>,
    details: Option<(&'static str, &'static str)>,
    control: impl IntoElement,
    cx: &App,
) -> Div {
    let label = h_flex()
        .gap_1p5()
        .child(div().min_w_0().text_sm().font_medium().child(label))
        .when_some(details, |this, (id, text)| {
            this.child(details_mark(id, text, cx))
        });
    h_flex()
        .gap_4()
        .px_5()
        .py_3()
        .justify_between()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(label)
                .when_some(help, |this, help| {
                    this.child(muted_text(help, cx).text_xs())
                }),
        )
        .child(div().flex_none().child(control))
}

impl Shell {
    pub(super) fn render_settings(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let config = &self.config;
        let language = config.language;

        let quality = config.stream_quality;
        let qualities = ButtonGroup::new("stream-quality")
            .outline()
            .small()
            .children(StreamQuality::ALL.iter().enumerate().map(|(ix, q)| {
                Button::new(("stream-quality", ix))
                    .label(q.label())
                    .selected(*q == quality)
            }))
            .on_click(cx.listener(|this, picked: &Vec<usize>, _, cx| {
                if let Some(ix) = picked.first() {
                    this.config.stream_quality = StreamQuality::ALL[*ix];
                    this.save_config();
                    cx.notify();
                }
            }));

        let languages = ButtonGroup::new("language")
            .outline()
            .small()
            .children(Language::ALL.iter().enumerate().map(|(ix, l)| {
                Button::new(("language", ix))
                    .label(l.native_name())
                    .selected(*l == language)
            }))
            .on_click(cx.listener(|this, picked: &Vec<usize>, window, cx| {
                if let Some(ix) = picked.first() {
                    this.config.language = Language::ALL[*ix];
                    this.save_config();
                    this.refresh_placeholders(window, cx);
                    cx.notify();
                }
            }));

        let switch = |id: &'static str, on: bool, set: fn(&mut Config, bool)| {
            Switch::new(id)
                .checked(on)
                .on_change(cx.listener(move |this, on: &bool, _, cx| {
                    set(&mut this.config, *on);
                    this.save_config();
                    cx.notify();
                }))
        };

        let motion_error = config.forward_motion
            && crate::motion::endpoint(&config.motion_ip, config.motion_port).is_err();

        v_flex()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .px_6()
            .py_5()
            .gap_4()
            .child(super::page_title(
                tr("Settings", "Ustawienia"),
                tr(
                    "Saved as you change them.",
                    "Zapisywane od razu po zmianie.",
                ),
                cx,
            ))
            .child(super::reveal(
                "settings-radio",
                section(IconName::Radio, tr("Streaming", "Strumieniowanie"), cx)
                    .child(row(
                        tr("Picture quality for guests", "Jakość obrazu dla gości"),
                        Some(tr(
                            "Applies during the session. A fixed quality locks the choice in the guests' Steam overlay.",
                            "Obowiązuje podczas sesji. Stała jakość blokuje wybór w nakładce Steam gości.",
                        )),
                        qualities,
                        cx,
                    ))
                    .child(row(
                        tr("Host bitrate per guest", "Bitrate hosta na gościa"),
                        Some(tr(
                            "Applies during the session. 0 uses your current Steam setting.",
                            "Obowiązuje podczas sesji. 0 używa bieżącego ustawienia Steam.",
                        )),
                        div().w(px(150.)).child(
                            NumberInput::new(&self.bitrate_input)
                                .small()
                                .suffix(muted_text("Mbps", cx).text_xs()),
                        ),
                        cx,
                    ))
                    .child(
                        v_flex()
                            .px_5()
                            .py_3()
                            .gap_1()
                            .border_t_1()
                            .border_color(theme.border)
                            .child(div().text_sm().child(tr(
                                "Each guest sets their codec preference on their own Steam device.",
                                "Każdy gość wybiera preferowany kodek na swoim urządzeniu w Steam.",
                            )))
                            .child(
                                div()
                                    .id("codec-help")
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(tr(
                                        "Steam > Settings > Remote Play > Advanced Client Options > HEVC Video (hover for help)",
                                        "Steam > Ustawienia > Remote Play > Zaawansowane opcje klienta > HEVC Video (najedź po wskazówki)",
                                    ))
                                    .tooltip(|window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(tr(
                                            "Enable HEVC Video to allow HEVC/H.265. For H.264, disable HEVC and any other optional codecs shown (AV1 or Pyrowave). Steam Link labels may vary.",
                                            "Włącz HEVC Video, aby zezwolić na HEVC/H.265. Dla H.264 wyłącz HEVC i inne widoczne opcjonalne kodeki (AV1 lub Pyrowave). Nazwy w Steam Link mogą się różnić.",
                                        ))
                                        .build(window, cx)
                                    }),
                            ),
                    ),
                30,
            ))
            .child(super::reveal(
                "settings-monitor",
                section(IconName::Monitor, tr("Interface", "Interfejs"), cx)
                    .child(row(tr("Language", "Język"), None, languages, cx))
                    .child(row(
                        tr(
                            "Copy each new guest link to the clipboard",
                            "Kopiuj każdy nowy link dla gościa do schowka",
                        ),
                        None,
                        switch("copy-link", config.copy_link_automatically, |c, v| {
                            c.copy_link_automatically = v
                        }),
                        cx,
                    ))
                    .child(row(
                        tr(
                            "Hide the window to the tray when a game starts",
                            "Chowaj okno do zasobnika, gdy gra startuje",
                        ),
                        Some(tr(
                            "Click the tray icon to bring it back. Ctrl+Alt+I copies a link for one more guest during the session.",
                            "Kliknij ikonę w zasobniku, by je przywrócić. Ctrl+Alt+I kopiuje link dla kolejnego gościa podczas sesji.",
                        )),
                        switch("hide-tray", config.hide_during_session, |c, v| {
                            c.hide_during_session = v
                        }),
                        cx,
                    ))
                    .child(row_with_details(
                        tr(
                            "Experimental: share only the game window for non-Steam games",
                            "Eksperymentalne: udostępniaj tylko okno gry spoza Steam",
                        ),
                        Some(tr(
                            "Steam captures the game through its overlay instead of streaming the whole desktop. If guests see a black screen, turn this off.",
                            "Steam przechwytuje grę przez swoją nakładkę zamiast całego pulpitu. Jeśli goście widzą czarny ekran, wyłącz to.",
                        )),
                        Some(("window-stream-details", tr(WINDOW_STREAM_DETAILS_EN, WINDOW_STREAM_DETAILS_PL))),
                        switch("window-stream", config.window_stream, |c, v| {
                            c.window_stream = v
                        }),
                        cx,
                    ))
                    .when(config.window_stream, |this| {
                        this.child(row(
                            tr(
                                "Share the desktop if Steam misses the game window",
                                "Udostępnij pulpit, jeśli Steam nie złapie okna gry",
                            ),
                            Some(tr(
                                "When Steam has not picked up the game within 45 s, guests get the whole desktop. Off: they see Steam's placeholder until it does.",
                                "Gdy Steam nie złapie gry w ciągu 45 s, goście dostają cały pulpit. Wyłączone: widzą obrazek zastępczy Steama, dopóki tego nie zrobi.",
                            )),
                            switch("window-fallback", config.window_fallback(), |c, v| {
                                c.set_window_fallback(v)
                            }),
                            cx,
                        ))
                    })
                    .child(row(
                        tr(
                            "Check GitHub for a new version on start",
                            "Przy starcie sprawdzaj na GitHubie, czy jest nowa wersja",
                        ),
                        Some(tr(
                            "One anonymous request to github.com. Nothing about you or your games is sent.",
                            "Jedno anonimowe zapytanie do github.com. Nic o Tobie ani Twoich grach nie jest wysyłane.",
                        )),
                        switch("check-updates", config.check_for_updates, |c, v| {
                            c.check_for_updates = v
                        }),
                        cx,
                    )),
                60,
            ))
            .child(super::reveal(
                "settings-users",
                section(IconName::Users, tr("Guests", "Goście"), cx)
                    .child(
                        div().px_5().pt_3().child(
                            muted_text(
                                tr(
                                    "What guests may use when they join. You can still change it live during a session.",
                                    "Z czego goście mogą korzystać po dołączeniu. W trakcie sesji nadal możesz to zmieniać na żywo.",
                                ),
                                cx,
                            )
                            .text_xs(),
                        ),
                    )
                    .child(row(
                        tr("Keyboard", "Klawiatura"),
                        None,
                        switch("guest-keyboard", config.guest_keyboard, |c, v| c.guest_keyboard = v),
                        cx,
                    ))
                    .child(row(
                        tr("Mouse", "Mysz"),
                        None,
                        switch("guest-mouse", config.guest_mouse, |c, v| c.guest_mouse = v),
                        cx,
                    ))
                    .child(row(
                        tr("Controller", "Kontroler"),
                        Some(tr(
                            "Automatic turns it on for games that support controllers.",
                            "Automatycznie włącza go w grach obsługujących pady.",
                        )),
                        self.controller_segments("settings-controller", cx),
                        cx,
                    ))
                    .child(row(
                        tr(
                            "Forward guest motion (Cemuhook UDP)",
                            "Przekazuj ruch kontrolerów gości (Cemuhook UDP)",
                        ),
                        Some(tr("Applies to the next session.", "Od następnej sesji.")),
                        switch("forward-motion", config.forward_motion, |c, v| c.forward_motion = v),
                        cx,
                    ))
                    .when(config.forward_motion, |this| {
                        this.child(
                            v_flex()
                                .px_5()
                                .pb_3()
                                .gap_2()
                                .child(
                                    h_flex()
                                        .gap_3()
                                        .child(muted_text(tr("Local IP", "Lokalny IP"), cx).text_xs())
                                        .child(div().w(px(150.)).child(Input::new(&self.motion_ip_input).small()))
                                        .child(muted_text("Port", cx).text_xs())
                                        .child(div().w(px(100.)).child(Input::new(&self.motion_port_input).small())),
                                )
                                .when(motion_error, |this| {
                                    this.child(div().text_xs().text_color(theme.danger).child(tr(
                                        "Enter a loopback IPv4 address (127.x.x.x) and a nonzero port.",
                                        "Podaj lokalny adres IPv4 (127.x.x.x) i niezerowy port.",
                                    )))
                                }),
                        )
                    }),
                90,
            ))
            .child(super::reveal(
                "settings-folderopen",
                section(IconName::FolderOpen, tr("Data", "Dane"), cx)
                    .child(
                        h_flex()
                            .px_5()
                            .py_3()
                            .gap_2()
                            .flex_wrap()
                            .child(
                                Button::new("clear-recent")
                                    .outline()
                                    .small()
                                    .icon(IconName::Trash)
                                    .label(tr("Clear recent games", "Wyczyść ostatnio uruchamiane"))
                                    .disabled(self.config.recent_games.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.config.recent_games.clear();
                                        this.save_config();
                                        this.refresh_entries();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("clear-history")
                                    .outline()
                                    .small()
                                    .icon(IconName::Trash)
                                    .label(tr("Clear session history", "Wyczyść historię sesji"))
                                    .disabled(self.config.history.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.config.history.clear();
                                        this.save_config();
                                        this.refresh_entries();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("copy-report")
                                    .outline()
                                    .small()
                                    .icon(IconName::Copy)
                                    .label(tr("Copy diagnostic report", "Kopiuj raport diagnostyczny"))
                                    .tooltip(tr(
                                        "Versions, Steam state, settings and the end of the log, for a GitHub issue. Your profile folder, SteamIDs and invite links are masked.",
                                        "Wersje, stan Steam, ustawienia i koniec logu, do zgłoszenia na GitHubie. Folder profilu, SteamID i linki zaproszeń są zamaskowane.",
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let report = crate::diagnostics::collect(
                                            &this.config,
                                            this.steam_path.as_deref(),
                                            this.steam_apps.len(),
                                        );
                                        cx.write_to_clipboard(ClipboardItem::new_string(report));
                                        this.notice = Some((
                                            tr(
                                                "Diagnostic report copied. Paste it into a GitHub issue.",
                                                "Raport diagnostyczny skopiowany. Wklej go do zgłoszenia na GitHubie.",
                                            )
                                            .into(),
                                            false,
                                        ));
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("open-log")
                                    .outline()
                                    .small()
                                    .icon(IconName::FolderOpen)
                                    .label(tr("Open log folder", "Otwórz folder z logiem"))
                                    .on_click(|_, _, _| {
                                        if let Some(dir) = crate::runner::get_log_path().parent() {
                                            let _ = std::process::Command::new("explorer").arg(dir).spawn();
                                        }
                                    }),
                            ),
                    )
                    .child(
                        v_flex()
                            .px_5()
                            .pb_3()
                            .gap_1()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(path_line(tr("Settings file", "Plik ustawień"), Config::config_path().display().to_string(), cx))
                            .child(path_line(
                                tr("Session log", "Log sesji"),
                                crate::runner::get_log_path().display().to_string(),
                                cx,
                            )),
                    ),
                120,
            ))
    }
}

fn path_line(label: &'static str, path: String, cx: &App) -> Div {
    h_flex()
        .gap_2()
        .child(div().flex_none().w(px(110.)).child(label))
        .child(div().min_w_0().truncate().child(mono(path, cx)))
}

#[cfg(test)]
mod tests {
    use super::*;
    // The window toolkit's glob export carries its own `test` macro; keep the standard one.
    use std::prelude::v1::test;

    #[test]
    fn the_window_stream_details_say_the_same_in_both_languages() {
        let lines = |t: &'static str| t.lines().map(str::trim).collect::<Vec<_>>();
        let (en, pl) = (
            lines(WINDOW_STREAM_DETAILS_EN),
            lines(WINDOW_STREAM_DETAILS_PL),
        );
        assert_eq!(en.len(), pl.len());
        for (e, p) in en.iter().zip(&pl) {
            assert_eq!(e.is_empty(), p.is_empty(), "{e} / {p}");
            assert_eq!(e.contains("480"), p.contains("480"), "{e} / {p}");
            assert_eq!(e.contains("Spacewar"), p.contains("Spacewar"), "{e} / {p}");
        }
    }

    #[test]
    fn an_empty_game_bitrate_follows_the_global_one() {
        assert_eq!(parse_game_bitrate(""), Some(None));
        assert_eq!(parse_game_bitrate("  "), Some(None));
        assert_eq!(parse_game_bitrate("0"), Some(Some(0)));
        assert_eq!(parse_game_bitrate(" 40 "), Some(Some(40)));
        assert_eq!(parse_game_bitrate("99999"), Some(Some(MAX_BITRATE_MBPS)));
        assert_eq!(parse_game_bitrate("4x"), None);
    }

    #[test]
    fn bitrate_is_clamped_and_empty_means_steam_default() {
        assert_eq!(parse_bitrate(""), Some(0));
        assert_eq!(parse_bitrate(" 40 "), Some(40));
        assert_eq!(parse_bitrate("999999999999"), Some(MAX_BITRATE_MBPS));
        assert_eq!(parse_bitrate("4o"), None);
        assert_eq!(parse_bitrate("-1"), None);
    }

    #[test]
    fn port_must_be_nonzero_and_fit_u16() {
        assert_eq!(parse_port("26760"), Some(26760));
        assert_eq!(parse_port("0"), None);
        assert_eq!(parse_port("65536"), None);
        assert_eq!(parse_port(""), None);
    }

    #[test]
    fn number_fields_accept_digits_only() {
        assert!(digits_only("") && digits_only("250"));
        assert!(!digits_only("2.5") && !digits_only("-1") && !digits_only("a"));
    }
}
