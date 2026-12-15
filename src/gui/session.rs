//! A running Remote Play Together session: host events folded into view state, and the dock that shows it.

use super::{Shell, mono, muted_text, reveal};
use crate::i18n::tr;
use crate::runner::{ActiveLaunch, LaunchPlan};
use crate::session::{HostCommand, HostEvent, InputKind};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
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
    /// Animate new links once without embedding invite URLs in element IDs.
    pub(super) link_revision: usize,
    pub ready: bool,
    pub motion: bool,
    pub guest_connected: bool,
    pub guests: Vec<String>,
    /// Friends (SteamID64) Steam sent an invite to.
    pub invited: Vec<u64>,
    /// Who Steam says holds each gamepad slot (0-based): `(steam, guest id)`.
    pub pads: std::collections::BTreeMap<u32, (u64, u32)>,
    pub finished: bool,
}

/// Gamepad slots offered for moving controllers, as in Steam's Remote Play Together window.
pub const PAD_SLOTS: u32 = 4;

/// Who holds a gamepad slot, for the pad row: "You" for the host's account (`host`), a friend's
/// name, "Guest N" for a link guest without a Steam account, "Steam user" for another account,
/// "-" when Steam has not said.
pub fn pad_owner(owner: Option<(u64, u32)>, host: u64, friends: &[crate::steam::Friend]) -> String {
    match owner {
        None => "-".into(),
        Some((0, guest)) => format!("{} {guest}", tr("Guest", "Gość")),
        Some((steam, _)) if steam == host => tr("You", "Ty").into(),
        Some((steam, _)) => friends
            .iter()
            .find(|f| f.steam == steam && !f.name.is_empty())
            .map(|f| f.name.clone())
            .unwrap_or_else(|| tr("Steam user", "Użytkownik Steam").into()),
    }
}

/// What a click on pad slot `slot` does with the slot picked before it: pick it, unpick it, or
/// swap the two (and unpick).
pub fn pad_click(picked: Option<u32>, slot: u32) -> (Option<u32>, Option<(u32, u32)>) {
    match picked {
        None => (Some(slot), None),
        Some(p) if p == slot => (None, None),
        Some(p) => (None, Some((p, slot))),
    }
}

impl SessionView {
    /// Player names and connection notifications can arrive in either order.
    fn guest_summary(&self) -> (bool, String) {
        if !self.guests.is_empty() {
            (true, self.guests.join(", "))
        } else if self.guest_connected {
            (true, tr("Guest connected", "Gość połączony").into())
        } else {
            (false, tr("Waiting for a guest", "Czekam na gościa").into())
        }
    }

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
                if self.link.as_ref() != Some(&url) {
                    self.link_revision = self.link_revision.wrapping_add(1);
                    self.link = Some(url.clone());
                }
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
            HostEvent::Pad {
                slot,
                steam: 0,
                guest: 0,
            } => {
                self.pads.remove(&slot);
            }
            HostEvent::Pad { slot, steam, guest } => {
                self.pads.insert(slot, (steam, guest));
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
    /// Pad slot picked in the pad row; the next slot clicked swaps with it.
    pub pad_pick: Option<u32>,
    /// The host's SteamID64 (0 when unknown), to name the host's own pad.
    pub host_steam: u64,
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

impl Shell {
    /// Gamepad slots 1-4 and who holds each. Click one slot, then another, to swap their
    /// controllers (player 1 in the game is slot 1).
    fn pad_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let Some(session) = self.session.as_ref() else {
            return div().into_any_element();
        };
        let picked = session.pad_pick;
        let slots = (0..PAD_SLOTS).map(|slot| {
            let owner = pad_owner(
                session.view.pads.get(&slot).copied(),
                session.host_steam,
                &self.friends,
            );
            let selected = picked == Some(slot);
            let mut button = Button::new(("pad-slot", slot as usize))
                .small()
                .label(format!("{} {}", slot + 1, owner))
                .tooltip(tr(
                    "Click a pad, then another one, to swap them",
                    "Kliknij pad, potem drugi, żeby je zamienić",
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(s) = this.session.as_mut() {
                        let (pick, swap) = pad_click(s.pad_pick, slot);
                        s.pad_pick = pick;
                        if let Some((a, b)) = swap {
                            s.launch.send(HostCommand::SwapPads(a, b));
                        }
                    }
                    cx.notify();
                }));
            button = if selected {
                button.primary()
            } else {
                button.outline()
            };
            button
        });
        h_flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .pt_2()
            .border_t_1()
            .border_color(theme.border)
            .child(
                div()
                    .text_xs()
                    .font_medium()
                    .text_color(theme.muted_foreground)
                    .child(tr("Pads", "Pady")),
            )
            .children(slots)
            .into_any_element()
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

        let (phase_id, accent, state, icon) = if view.finished {
            (
                "dock-ended",
                theme.muted_foreground,
                tr("Ended", "Zakończona"),
                IconName::CircleStop,
            )
        } else if view.ready {
            (
                "dock-live",
                theme.success,
                tr("Live", "Aktywna"),
                IconName::Radio,
            )
        } else {
            (
                "dock-starting",
                theme.warning,
                tr("Starting", "Startuje"),
                IconName::Radio,
            )
        };

        let guests = (view.ready && !view.finished).then(|| {
            let (connected, names) = view.guest_summary();
            h_flex()
                .id("connected-guests")
                .gap_1p5()
                .max_w(px(174.))
                .text_xs()
                .text_color(if connected {
                    theme.success
                } else {
                    theme.muted_foreground
                })
                .child(Icon::new(IconName::Users).xsmall())
                .child(reveal(
                    (
                        "guest-arrival",
                        view.guests.len() * 2 + usize::from(connected),
                    ),
                    div().min_w_0().truncate().child(names.clone()),
                    30,
                ))
                .tooltip(move |window, cx| Tooltip::new(names.clone()).build(window, cx))
        });
        let status = view.status.clone();
        let header = h_flex()
            .gap_3()
            .child(reveal(
                phase_id,
                h_flex()
                    .flex_none()
                    .gap_1p5()
                    .px_2()
                    .py_1()
                    .rounded_full()
                    .bg(accent.opacity(0.12))
                    .text_color(accent)
                    .text_xs()
                    .font_semibold()
                    .child(Icon::new(icon).small())
                    .child(state),
                0,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_semibold()
                            .truncate()
                            .child(session.launch.game_name.clone()),
                    )
                    .child(
                        muted_text(status.clone(), cx)
                            .id("session-status")
                            .text_xs()
                            .truncate()
                            .tooltip(move |window, cx| {
                                Tooltip::new(status.clone()).build(window, cx)
                            }),
                    ),
            )
            .children(guests)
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

        // Keep long warnings and expanded help scrollable even at minimum window height.
        let panel = |content: Div| {
            div()
                .id("session-dock")
                .flex_none()
                .max_h(px(280.))
                .overflow_y_scroll()
                .border_t_1()
                .border_color(accent.opacity(0.4))
                .bg(theme.sidebar)
                .child(content)
                .into_any_element()
        };
        let mut dock = v_flex()
            .gap_2p5()
            .px_5()
            .py_3()
            .child(header)
            .children(error)
            .children(warnings);

        if view.finished {
            return Some(panel(dock));
        }

        if let Some(link) = view.link.clone() {
            let copy = link.clone();
            dock = dock.child(
                h_flex()
                    .gap_2()
                    .child(reveal(
                        ("link-arrival", view.link_revision),
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .px_3()
                            .h_8()
                            .rounded(theme.radius)
                            .border_1()
                            .border_color(theme.ring.opacity(0.32))
                            .bg(theme.ring.opacity(0.06))
                            .child(Icon::new(IconName::Link).small().text_color(theme.ring))
                            .child(div().text_xs().truncate().child(mono(link, cx))),
                        45,
                    ))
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
            dock = dock.child(
                h_flex()
                    .flex_wrap()
                    .gap_x_4()
                    .gap_y_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(theme.border)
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
                    ),
            );
            if session.controller {
                dock = dock.child(self.pad_row(cx));
            }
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
                            .px_2()
                            .py_1()
                            .rounded(theme.radius)
                            .bg(theme.warning.opacity(0.1))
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

        Some(panel(dock))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The window toolkit's glob export carries its own `test` macro; keep the standard one.
    use std::prelude::v1::test;

    #[test]
    fn link_motion_restarts_only_for_a_different_invite() {
        let mut view = SessionView::default();
        for (link, revision) in [("first", 1), ("first", 1), ("next", 2)] {
            view.apply(HostEvent::Link(link.into()), false);
            assert_eq!(view.link_revision, revision);
        }
    }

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
    fn guest_summary_accepts_either_event_order() {
        let mut view = SessionView::default();
        assert!(!view.guest_summary().0);
        view.apply(HostEvent::GuestConnected, false);
        assert!(view.guest_summary().0);
        for connected in [false, true] {
            view.guest_connected = connected;
            view.guests = vec!["Ala".into(), "Łukasz".into()];
            assert_eq!(view.guest_summary(), (true, "Ala, Łukasz".into()));
        }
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
    fn pads_follow_steams_slot_reports() {
        let mut view = SessionView::default();
        view.apply(
            HostEvent::Pad {
                slot: 0,
                steam: 7,
                guest: 0,
            },
            true,
        );
        view.apply(
            HostEvent::Pad {
                slot: 1,
                steam: 0,
                guest: 2,
            },
            true,
        );
        view.apply(
            HostEvent::Pad {
                slot: 0,
                steam: 0,
                guest: 2,
            },
            true,
        );
        assert_eq!(view.pads.get(&0), Some(&(0, 2)));
        assert_eq!(view.pads.get(&1), Some(&(0, 2)));
        view.apply(
            HostEvent::Pad {
                slot: 1,
                steam: 0,
                guest: 0,
            },
            true,
        );
        assert_eq!(view.pads.get(&1), None);
        assert!(view.link.is_none());
    }

    #[test]
    fn pad_owner_names_friends_and_link_guests() {
        let friends = [crate::steam::Friend {
            steam: 7,
            name: "Ala".into(),
            avatar: None,
            presence: None,
        }];
        assert_eq!(pad_owner(Some((7, 0)), 9, &friends), "Ala");
        assert_eq!(pad_owner(Some((9, 0)), 9, &friends), "You");
        assert_eq!(pad_owner(Some((0, 3)), 9, &friends), "Guest 3");
        assert_eq!(pad_owner(Some((8, 0)), 9, &friends), "Steam user");
        assert_eq!(pad_owner(None, 9, &friends), "-");
        // An unknown host (0) never claims a link guest's slot.
        assert_eq!(pad_owner(Some((0, 3)), 0, &friends), "Guest 3");
    }

    #[test]
    fn two_clicks_swap_pads_and_one_click_back_unpicks() {
        assert_eq!(pad_click(None, 2), (Some(2), None));
        assert_eq!(pad_click(Some(2), 2), (None, None));
        assert_eq!(pad_click(Some(2), 0), (None, Some((2, 0))));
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
