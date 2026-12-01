//! The how-to page. The steps are shared with the console interface.

use super::{Shell, muted_text};
use crate::i18n::tr;
use gpui_kit::component::{ActiveTheme, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The guide, shared with the console interface: (title, text).
pub fn guide_steps() -> [(&'static str, &'static str); 7] {
    [
        (
            tr("1. Launch a game", "1. Uruchom grę"),
            tr(
                "Start Steam and sign in. Pick a game and press \"Launch with Remote Play Together\".",
                "Włącz Steam i zaloguj się. Wybierz grę i kliknij \"Uruchom z Remote Play Together\".",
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
                "In the game: Shift+Tab -> Controller settings -> for every controller (yours and the guests') choose a layout from the \"Gamepad\" template. Once is enough.",
                "W grze: Shift+Tab -> Ustawienia kontrolera -> dla każdego pada (swojego i gości) wybierz układ z szablonu \"Gamepad\". Wystarczy raz.",
            ),
        ),
        (
            tr(
                "6. More than 60 FPS for the guest",
                "6. Więcej niż 60 klatek u gościa",
            ),
            tr(
                "The guest sets the limit on their side: Steam -> Settings -> Remote Play -> advanced client options -> Framerate limit (up to 240) and Quality \"Fast\". Their display has to support it.",
                "Limit ustawia gość u siebie: Steam -> Ustawienia -> Remote Play -> zaawansowane ustawienia klienta -> Limit klatek (do 240) i Jakość \"Szybko\". Potrzebny monitor o takim odświeżaniu.",
            ),
        ),
        (
            tr(
                "7. Steam games and non-Steam games",
                "7. Gry ze Steam i spoza Steam",
            ),
            tr(
                "A Steam game is started by Steam under its own AppID and guests see the game window. A non-Steam game runs with the Steam overlay and guests see your whole desktop, so close private windows first.",
                "Gra ze Steam startuje przez Steam pod własnym AppID, a goście widzą okno gry. Gra spoza Steam startuje z nakładką Steam, a goście widzą cały pulpit, więc najpierw zamknij prywatne okna.",
            ),
        ),
    ]
}

/// Splits "3. Your friend joins" into ("3", "Your friend joins").
fn split_number(title: &str) -> (&str, &str) {
    title.split_once(". ").unwrap_or(("", title))
}

impl Shell {
    pub(super) fn render_guide(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        v_flex()
            .id("guide")
            .size_full()
            .overflow_y_scroll()
            .px_8()
            .py_6()
            .gap_6()
            .child(super::page_title(
                tr("How it works", "Jak to działa"),
                tr(
                    "Seven steps from launch to a friend playing with you.",
                    "Siedem kroków od uruchomienia do wspólnej gry ze znajomym.",
                ),
                cx,
            ))
            .child(
                v_flex()
                    .max_w(px(720.))
                    .gap_px()
                    .rounded(theme.radius_lg)
                    .border_1()
                    .border_color(theme.border)
                    .overflow_hidden()
                    .children(
                        guide_steps()
                            .into_iter()
                            .enumerate()
                            .map(|(ix, (title, body))| {
                                let (number, title) = split_number(title);
                                h_flex()
                                    .items_start()
                                    .gap_4()
                                    .px_5()
                                    .py_4()
                                    .when(ix > 0, |s| s.border_t_1().border_color(theme.border))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_none()
                                            .items_center()
                                            .justify_center()
                                            .size_6()
                                            .rounded_full()
                                            .border_1()
                                            .border_color(theme.border)
                                            .text_xs()
                                            .font_medium()
                                            .child(number.to_string()),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .child(title.to_string()),
                                            )
                                            .child(muted_text(body, cx).text_sm()),
                                    )
                            }),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The window toolkit's glob export carries its own `test` macro; keep the standard one.
    use std::prelude::v1::test;

    #[test]
    fn every_step_title_carries_its_number() {
        for (ix, (title, body)) in guide_steps().iter().enumerate() {
            let (number, rest) = split_number(title);
            assert_eq!(number, (ix + 1).to_string());
            assert!(!rest.is_empty() && !body.is_empty());
        }
    }
}
