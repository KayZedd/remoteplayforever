//! The how-to page. The steps are shared with the console interface.

use super::{Shell, muted_text};
use crate::i18n::tr;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The guide, shared with the console interface: (title, text).
pub fn guide_steps() -> [(&'static str, &'static str); 7] {
    [
        (
            tr("1. Launch a game", "1. Uruchom grę"),
            tr(
                "Start Steam and sign in. Pick a game and click “Start shared session”.",
                "Włącz Steam i zaloguj się. Wybierz grę i kliknij „Rozpocznij wspólną sesję”.",
            ),
        ),
        (
            tr("2. Send the link", "2. Wyślij link"),
            tr(
                "A few seconds later the guest link is on your clipboard. Paste it to a friend (Steam, Discord). One link is for one person; press \"Another guest\" for the next one.",
                "Po kilku sekundach link dla gościa trafia do schowka. Wklej go znajomemu (Steam, Discord). Jeden link to jedna osoba, dla kolejnej kliknij \"Kolejny gość\".",
            ),
        ),
        (
            tr("3. Your friend joins", "3. Znajomy dołącza"),
            tr(
                "They open the link in Steam or in the free Steam Link app (PC, Mac, Android, iOS). They need neither the game nor a fast computer.",
                "Otwiera link w Steam albo w darmowej aplikacji Steam Link (PC, Mac, Android, iOS). Nie musi mieć gry ani mocnego komputera.",
            ),
        ),
        (
            tr("4. Controls", "4. Sterowanie"),
            tr(
                "The session card turns the guests' keyboard, mouse and controller on and off, live. Steam presents a guest's controller as the next player.",
                "W panelu sesji włączasz i wyłączasz gościom klawiaturę, mysz i kontroler, na żywo. Steam podaje pada gościa jako kolejnego gracza.",
            ),
        ),
        (
            tr(
                "5. Controller ignored by a non-Steam game?",
                "5. Pad nie działa w grze spoza Steam?",
            ),
            tr(
                "In the game: Shift+Tab → Controller settings → for every controller (yours and the guests') choose a layout from the \"Gamepad\" template. Once is enough.",
                "W grze: Shift+Tab → Ustawienia kontrolera → dla każdego pada (swojego i gości) wybierz układ z szablonu \"Gamepad\". Wystarczy raz.",
            ),
        ),
        (
            tr(
                "6. More than 60 FPS for the guest",
                "6. Więcej niż 60 klatek u gościa",
            ),
            tr(
                "The guest sets the limit on their side: Steam → Settings → Remote Play → advanced client options → Framerate limit (up to 240) and Quality \"Fast\". Their display has to support it.",
                "Limit ustawia gość u siebie: Steam → Ustawienia → Remote Play → zaawansowane ustawienia klienta → Limit klatek (do 240) i Jakość \"Szybko\". Potrzebny monitor o takim odświeżaniu.",
            ),
        ),
        (
            tr(
                "7. Steam games and non-Steam games",
                "7. Gry ze Steam i spoza Steam",
            ),
            tr(
                "A Steam game is started by Steam under its own AppID and guests see the game window. Close private windows before starting a non-Steam game. Guests may see your whole desktop if window capture is off or Steam falls back to desktop sharing.",
                "Gra ze Steam startuje przez Steam pod własnym AppID, a goście widzą okno gry. Przed startem gry spoza Steam zamknij prywatne okna. Goście mogą zobaczyć cały pulpit, także wtedy, gdy Steam awaryjnie przełączy się z okna gry na pulpit.",
            ),
        ),
    ]
}

/// Splits "3. Your friend joins" into ("3", "Your friend joins").
fn split_number(title: &str) -> (&str, &str) {
    title.split_once(". ").unwrap_or(("", title))
}

// The console numbers all seven topics. Only the first three form a sequence.
const START_STEPS: usize = 3;
const TIP_ICONS: [IconName; 4] = [
    IconName::Keyboard,
    IconName::Gamepad2,
    IconName::Radio,
    IconName::Monitor,
];

impl Shell {
    pub(super) fn render_guide(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let topics = guide_steps();
        let (steps, tips) = topics.split_at(START_STEPS);
        let copy = |title: &'static str, body: &'static str| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().font_semibold().child(title))
                .child(muted_text(body, cx).text_sm())
        };

        v_flex()
            .id("guide")
            .size_full()
            .overflow_y_scroll()
            .px_6()
            .py_5()
            .gap_4()
            .child(super::page_title(
                tr("How it works", "Jak to działa"),
                tr(
                    "Three steps to play together.",
                    "Trzy kroki do wspólnej gry.",
                ),
                cx,
            ))
            .child(super::reveal(
                "guide-start",
                v_flex()
                    .flex_none()
                    .pt_2()
                    .children(steps.iter().enumerate().map(|(ix, &(title, body))| {
                        let (number, title) = split_number(title);
                        h_flex()
                            .relative()
                            .items_start()
                            .gap_4()
                            .when(ix + 1 < steps.len(), |row| {
                                row.pb_5().child(
                                    div()
                                        .absolute()
                                        .left(px(15.5))
                                        .top(px(32.))
                                        .bottom_0()
                                        .w(px(1.))
                                        .bg(theme.border),
                                )
                            })
                            .child(
                                h_flex()
                                    .flex_none()
                                    .justify_center()
                                    .size(px(32.))
                                    .rounded_full()
                                    .bg(theme.muted)
                                    .border_1()
                                    .border_color(theme.border)
                                    .font_semibold()
                                    .child(number),
                            )
                            .child(copy(title, body))
                    })),
                30,
            ))
            .child(super::reveal(
                "guide-tips",
                v_flex()
                    .flex_none()
                    .pt_2()
                    .child(
                        div()
                            .text_lg()
                            .font_semibold()
                            .child(tr("Controls and streaming", "Sterowanie i transmisja")),
                    )
                    .children(tips.iter().zip(TIP_ICONS).enumerate().map(
                        |(ix, (&(title, body), icon))| {
                            h_flex()
                                .items_start()
                                .gap_4()
                                .py_3()
                                .when(ix > 0, |row| row.border_t_1().border_color(theme.border))
                                .child(h_flex().flex_none().justify_center().size(px(32.)).child(
                                    Icon::new(icon).small().text_color(theme.muted_foreground),
                                ))
                                .child(copy(split_number(title).1, body))
                        },
                    )),
                80,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The window toolkit's glob export carries its own `test` macro; keep the standard one.
    use std::prelude::v1::test;

    #[test]
    fn each_reference_topic_has_an_icon() {
        assert_eq!(guide_steps().len(), START_STEPS + TIP_ICONS.len());
    }

    #[test]
    fn every_step_title_carries_its_number() {
        for (ix, (title, body)) in guide_steps().iter().enumerate() {
            let (number, rest) = split_number(title);
            assert_eq!(number, (ix + 1).to_string());
            assert!(!rest.is_empty() && !body.is_empty());
        }
    }
}
