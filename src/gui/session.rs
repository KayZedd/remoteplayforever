//! A running Remote Play Together session: host events folded into view state, and the dock that shows it.

use super::{Shell, mono, muted_text};
use crate::i18n::tr;
use crate::runner::{ActiveLaunch, LaunchPlan};
use crate::session::{HostCommand, HostEvent, InputKind};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::*;

/// What the session dock shows: the host's events folded into plain state.
#[derive(Default)]
pub struct SessionView {
    pub status: String,
    pub error: Option<String>,
    /// Host warnings, each shown once for the rest of the session.
    pub warnings: Vec<String>,
    pub link: Option<String>,
    pub ready: bool,
    pub motion: bool,
    pub guest_connected: bool,
    pub guests: Vec<String>,
    /// Friends (SteamID64) Steam sent an invite to.
    pub invited: Vec<u64>,
    pub finished: bool,
}

impl SessionView {
    /// Folds one host event into the view. Returns a guest link that should go on the clipboard.
    pub fn apply(&mut self, event: HostEvent, copy_link: bool) -> Option<String> {
        match event {
            HostEvent::Status(msg) => self.status = msg,
            HostEvent::Link(url) => {
                self.status = if copy_link {
                    tr(
                        "Guest link copied to the clipboard. Send it to a friend.",
                        "Link dla gościa skopiowany do schowka. Wyślij go znajomemu.",
                    )
                } else {
                    tr(
                        "Guest link ready. Copy it and send it to a friend.",
                        "Link dla gościa gotowy. Skopiuj go i wyślij znajomemu.",
                    )
                }
                .into();
                self.link = Some(url.clone());
                return copy_link.then_some(url);
            }
            HostEvent::MotionDisabled => self.motion = false,
            HostEvent::Ready => self.ready = true,
            HostEvent::GuestConnected => self.guest_connected = true,
            HostEvent::Player { name, .. } => {
                if !self.guests.contains(&name) {
                    self.guests.push(name);
                }
            }
            HostEvent::Invited(steam) => {
                if !self.invited.contains(&steam) {
                    self.invited.push(steam);
                }
                self.status = tr(
                    "Invite sent. It shows up in your friend's Steam chat.",
                    "Zaproszenie wysłane. Pojawi się na czacie Steam znajomego.",
                )
                .into();
            }
            // The window keeps the friend list; see `Shell::poll_session`.
            HostEvent::Friends(_) => {}
            HostEvent::Error(msg) => self.error = Some(msg),
            HostEvent::Warning(msg) => {
                if !self.warnings.contains(&msg) {
                    self.warnings.push(msg);
                }
            }
            HostEvent::Stopped => self.status = tr("Session ended.", "Sesja zakończona.").into(),
        }
        None
    }
}

/// A launched game and the state of its Remote Play Together session.
pub struct ActiveSession {
    pub launch: ActiveLaunch,
    pub view: SessionView,
    pub keyboard: bool,
    pub mouse: bool,
    pub controller: bool,
    /// The next link goes to the clipboard whatever the setting says (asked by the hotkey).
    pub copy_next_link: bool,
    /// The launched executable, for the session history.
    pub path: std::path::PathBuf,
    /// When the session went live (seconds since 1970); `None` until then.
    pub live_since: Option<u64>,
    /// Everyone who joined, for the session history.
    pub players: Vec<crate::config::SessionGuest>,
    /// Friends (SteamID64) to invite as soon as the session is live ("Play again").
    pub pending_invites: Vec<u64>,
}

impl ActiveSession {
    fn input_mut(&mut self, kind: InputKind) -> &mut bool {
        match kind {
            InputKind::Keyboard => &mut self.keyboard,
            InputKind::Mouse => &mut self.mouse,
            InputKind::Controller => &mut self.controller,
        }
    }
}

fn input_hint(kind: InputKind) -> &'static str {
    match kind {
        InputKind::Keyboard => tr(
            "Let guests type in the game. Takes effect immediately.",
            "Pozwól gościom pisać w grze. Działa od razu.",
        ),
        InputKind::Mouse => tr(
            "Let guests move the mouse. Takes effect immediately.",
            "Pozwól gościom używać myszy. Działa od razu.",
        ),
        InputKind::Controller => tr(
            "Let guests use their controllers. Takes effect immediately.",
            "Pozwól gościom używać padów. Działa od razu.",
        ),
    }
}

impl Shell {
    pub(super) fn render_session_dock(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session.as_ref()?;
        let theme = cx.theme().clone();
        let view = &session.view;

        let (dot, state) = if view.finished {
            (theme.muted_foreground, tr("ended", "zakończona"))
        } else if view.ready {
            (theme.success, tr("live", "aktywna"))
        } else {
            (theme.warning, tr("starting", "startuje"))
        };

        let header = h_flex()
            .gap_3()
            .child(div().size_2().flex_none().rounded_full().bg(dot))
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
                                    .font_semibold()
                                    .truncate()
                                    .child(session.launch.game_name.clone()),
                            )
                            .child(div().text_xs().text_color(dot).child(state)),
                    )
                    .child(muted_text(view.status.clone(), cx).text_xs().truncate()),
            )
            .child(if view.finished {
                Button::new("close-session")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .label(tr("Close", "Zamknij"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session = None;
                        cx.notify();
                    }))
            } else {
                Button::new("end-session")
                    .outline()
                    .small()
                    .icon(IconName::CircleStop)
                    .label(tr("End session", "Zakończ sesję"))
                    .tooltip(tr(
                        "Disconnects the guests. The game keeps running.",
                        "Rozłącza gości. Gra działa dalej.",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(s) = this.session.as_mut() {
                            s.launch.send(HostCommand::Stop);
                            s.view.status =
                                tr("Ending the session...", "Kończenie sesji...").into();
                        }
                        cx.notify();
                    }))
            });

        let error = view.error.clone().map(|err| {
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(theme.danger)
                .child(Icon::new(IconName::CircleX).small())
                .child(err)
        });

        let warnings = view.warnings.iter().map(|warning| {
            h_flex()
                .gap_2()
                .text_sm()
                .text_color(theme.warning)
                .child(Icon::new(IconName::TriangleAlert).small())
                .child(warning.clone())
        });

        let mut dock = v_flex()
            .flex_none()
            .gap_3()
            .px_6()
            .py_4()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .child(header)
            .children(error)
            .children(warnings);

        if view.finished {
            return Some(dock.into_any_element());
        }

        if let Some(link) = view.link.clone() {
            let copy = link.clone();
            dock = dock.child(
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .px_3()
                            .h_8()
                            .rounded(theme.radius)
                            .border_1()
                            .border_color(theme.input)
                            .bg(theme.background)
                            .child(Icon::new(IconName::Link).xsmall().text_color(theme.muted_foreground))
                            .child(div().text_xs().truncate().child(mono(link, cx))),
                    )
                    .child(
                        Button::new("copy-link")
                            .primary()
                            .small()
                            .icon(IconName::Copy)
                            .label(tr("Copy", "Kopiuj"))
                            .tooltip(tr(
                                "Copy the guest link to the clipboard",
                                "Skopiuj link dla gościa do schowka",
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                                if let Some(s) = this.session.as_mut() {
                                    s.view.status = tr(
                                        "Link copied to the clipboard.",
                                        "Link skopiowany do schowka.",
                                    )
                                    .into();
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("hide-to-tray")
                            .ghost()
                            .small()
                            .icon(IconName::Minimize2)
                            .tooltip(format!(
                                "{} {}",
                                tr(
                                    "Hide the window to the notification area; click the icon to bring it back. During the session",
                                    "Schowaj okno do obszaru powiadomień; kliknij ikonę, by je przywrócić. Podczas sesji",
                                ),
                                tr(
                                    &format!("{} copies a link for one more guest.", crate::tray::HOTKEY_LABEL),
                                    &format!("{} kopiuje link dla kolejnego gościa.", crate::tray::HOTKEY_LABEL),
                                ),
                            ))
                            .disabled(self.tray.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_hidden(true);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("another-guest")
                            .outline()
                            .small()
                            .icon(IconName::UserPlus)
                            .label(tr("Another guest", "Kolejny gość"))
                            .tooltip(tr(
                                "One link is for one person. Create a new one for the next player.",
                                "Jeden link jest dla jednej osoby. Utwórz nowy dla kolejnego gracza.",
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(s) = this.session.as_mut() {
                                    s.launch.send(HostCommand::AddLink);
                                    s.view.status = tr(
                                        "Creating a link for another guest...",
                                        "Tworzenie linku dla kolejnego gościa...",
                                    )
                                    .into();
                                }
                                cx.notify();
                            })),
                    ),
            );
        }

        if view.ready {
            let inputs = [
                (
                    InputKind::Keyboard,
                    tr("Keyboard", "Klawiatura"),
                    session.keyboard,
                ),
                (InputKind::Mouse, tr("Mouse", "Mysz"), session.mouse),
                (
                    InputKind::Controller,
                    tr("Controller", "Kontroler"),
                    session.controller,
                ),
            ];
            let switches = inputs.into_iter().map(|(kind, label, on)| {
                Switch::new(("guest-input", kind as usize))
                    .small()
                    .label(label)
                    .checked(on)
                    .tooltip(input_hint(kind))
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        if let Some(s) = this.session.as_mut() {
                            *s.input_mut(kind) = *on;
                            s.launch.send(HostCommand::SetInput(kind, *on));
                        }
                        cx.notify();
                    }))
            });
            let guests = if !view.guests.is_empty() {
                div().text_color(theme.success).child(format!(
                    "{}: {}",
                    tr("Connected", "Połączeni"),
                    view.guests.join(", ")
                ))
            } else if view.guest_connected {
                div()
                    .text_color(theme.success)
                    .child(tr("Guest connected", "Gość połączony"))
            } else {
                div()
                    .text_color(theme.muted_foreground)
                    .child(tr("Waiting for a guest...", "Czekam na gościa..."))
            };

            dock = dock.child(
                h_flex()
                    .flex_wrap()
                    .gap_x_5()
                    .gap_y_2()
                    .text_sm()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(theme.muted_foreground)
                            .child(tr("Guests may use", "Goście mogą używać")),
                    )
                    .children(switches)
                    .child(
                        Switch::new("guest-motion")
                            .small()
                            .label(tr("Motion", "Ruch"))
                            .checked(view.motion)
                            .tooltip(tr(
                                "Forward guest controller motion over Cemuhook UDP while controller input is allowed.",
                                "Przekazuj ruch kontrolerów gości przez Cemuhook UDP, gdy kontrolery są dozwolone.",
                            ))
                            .on_change(cx.listener(|this, on: &bool, _, cx| {
                                if let Some(s) = this.session.as_mut() {
                                    s.view.motion = *on;
                                    s.launch.send(HostCommand::SetMotion(*on));
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .ml_auto()
                            .child(Icon::new(IconName::Users).xsmall().text_color(theme.muted_foreground))
                            .child(guests.text_xs()),
                    ),
            );
        }

        if session.launch.plan == LaunchPlan::External {
            let open = self.controller_tip_open;
            dock = dock.child(
                v_flex()
                    .gap_1()
                    .text_xs()
                    .child(
                        h_flex()
                            .gap_2()
                            .text_color(theme.warning)
                            .child(Icon::new(IconName::TriangleAlert).xsmall())
                            .child(tr(
                                "Guests see your whole desktop, not just the game window. Close private windows.",
                                "Goście widzą cały Twój pulpit, nie tylko okno gry. Zamknij prywatne okna.",
                            )),
                    )
                    .child(
                        Collapsible::new()
                            .open(open)
                            .child(
                                h_flex()
                                    .id("controller-tip")
                                    .gap_1()
                                    .cursor_pointer()
                                    .text_color(theme.muted_foreground)
                                    .hover(|s| s.text_color(theme.foreground))
                                    .child(
                                        Icon::new(if open {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .xsmall(),
                                    )
                                    .child(tr("Controller ignored by the game?", "Pad nie działa w grze?"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.controller_tip_open = !this.controller_tip_open;
                                        cx.notify();
                                    })),
                            )
                            .content(
                                div()
                                    .pl_4()
                                    .text_color(theme.muted_foreground)
                                    .child(super::guide::guide_steps()[4].1),
                            ),
                    ),
            );
        }

        Some(dock.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The window toolkit's glob export carries its own `test` macro; keep the standard one.
    use std::prelude::v1::test;

    #[test]
    fn link_event_is_copied_only_when_enabled() {
        let mut view = SessionView::default();
        let url = "https://s.team/rpt/1".to_string();
        assert_eq!(
            view.apply(HostEvent::Link(url.clone()), true),
            Some(url.clone())
        );
        assert_eq!(view.link.as_deref(), Some(url.as_str()));

        let mut view = SessionView::default();
        assert_eq!(view.apply(HostEvent::Link(url.clone()), false), None);
        assert_eq!(view.link.as_deref(), Some(url.as_str()));
    }

    #[test]
    fn events_fold_into_the_view() {
        let mut view = SessionView::default();
        view.apply(HostEvent::Status("hi".into()), false);
        view.apply(HostEvent::Ready, false);
        view.apply(HostEvent::GuestConnected, false);
        view.apply(HostEvent::Error("boom".into()), false);
        view.apply(HostEvent::Warning("off".into()), false);
        view.apply(HostEvent::Status("later".into()), false);
        view.apply(HostEvent::Warning("off".into()), false);
        assert_eq!(
            view.warnings,
            vec!["off".to_string()],
            "kept past later status, once"
        );
        view.apply(HostEvent::Status("hi".into()), false);
        assert_eq!(view.status, "hi");
        assert!(view.ready && view.guest_connected);
        assert_eq!(view.error.as_deref(), Some("boom"));
    }

    #[test]
    fn a_guest_is_listed_once() {
        let mut view = SessionView::default();
        for _ in 0..3 {
            view.apply(
                HostEvent::Player {
                    slot: 1,
                    steam: 7,
                    name: "Ala".into(),
                },
                false,
            );
        }
        assert_eq!(view.guests, ["Ala"]);
    }

    #[test]
    fn an_invited_friend_is_remembered_once() {
        let mut view = SessionView::default();
        assert_eq!(view.apply(HostEvent::Invited(9), true), None);
        view.apply(HostEvent::Invited(9), true);
        view.apply(HostEvent::Invited(4), true);
        assert_eq!(view.invited, [9, 4]);
        assert!(view.status.starts_with("Invite sent"));
        assert!(view.link.is_none());
    }

    #[test]
    fn stop_and_motion_events_update_the_view() {
        let mut view = SessionView {
            motion: true,
            ..SessionView::default()
        };
        view.apply(HostEvent::MotionDisabled, false);
        view.apply(HostEvent::Stopped, false);
        assert!(!view.motion);
        assert_eq!(view.status, "Session ended.");
    }
}
