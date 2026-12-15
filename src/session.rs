//! Parent side of the Remote Play Together session: spawns the out-of-process host
//! (`remoteplayforever.exe --host-session`, see `rpt.rs`) and talks to it over a line protocol.

use anyhow::{Context, Result};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use crate::i18n::tr;
use serde::{Deserialize, Serialize};

/// Every protocol line the host prints starts with this, so log noise on stdout is ignored.
pub const PREFIX: &str = "@RPT ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    Keyboard,
    Mouse,
    Controller,
}

/// What guests are allowed to use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuestInputs {
    pub keyboard: bool,
    pub mouse: bool,
    pub controller: bool,
}

/// What a friend is doing, as Steam reports it to the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Presence {
    /// Playing a game (AppID; 0 for a non-Steam game).
    InGame(u32),
    Online,
    Away,
    Offline,
}

/// One of the signed-in user's Steam friends, from the Steam client itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FriendState {
    /// SteamID64
    pub steam: u64,
    pub name: String,
    pub presence: Presence,
}

/// Host -> parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostEvent {
    Status(String),
    Link(String),
    GuestConnected,
    MotionDisabled,
    Player {
        slot: u32,
        steam: u64,
        name: String,
    },
    /// Steam accepted an invite to this friend (SteamID64).
    Invited(u64),
    /// Steam put a controller of this player in gamepad slot `slot` (0-based; slot 0 is
    /// player 1 in the game). `steam` 0 with a `guest` id is a link guest without an account;
    /// `steam` 0 and `guest` 0 is a free slot.
    Pad {
        slot: u32,
        steam: u64,
        guest: u32,
    },
    /// The whole friend list, as the Steam client knows it now.
    Friends(Vec<FriendState>),
    Error(String),
    /// Something the host should know for the rest of the session; the session goes on.
    Warning(String),
    Ready,
    Stopped,
}

/// Parent -> host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostCommand {
    AddLink,
    /// Invite a Steam friend (SteamID64) directly; it arrives in their Steam chat.
    Invite(u64),
    /// Open Steam's own Remote Play Together invite window over the game.
    ShowInviteUi,
    SetMotion(bool),
    SetInput(InputKind, bool),
    /// Swap the controllers in two gamepad slots (0-based), like dragging a controller to
    /// another player in Steam's Remote Play Together window.
    SwapPads(u32, u32),
    Stop,
}

fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

impl HostEvent {
    pub fn to_line(&self) -> String {
        let body = match self {
            HostEvent::Status(s) => format!("STATUS {}", one_line(s)),
            HostEvent::Link(u) => format!("LINK {}", one_line(u)),
            HostEvent::MotionDisabled => "MOTION_DISABLED".into(),
            HostEvent::GuestConnected => "GUEST_CONNECTED".to_string(),
            HostEvent::Player { slot, steam, name } => {
                format!("PLAYER {slot} {steam} {}", one_line(name))
            }
            HostEvent::Invited(steam) => format!("INVITED {steam}"),
            HostEvent::Pad { slot, steam, guest } => format!("PAD {slot} {steam} {guest}"),
            HostEvent::Friends(list) => format!(
                "FRIENDS {}",
                serde_json::to_string(list).unwrap_or_else(|_| "[]".into())
            ),
            HostEvent::Error(s) => format!("ERROR {}", one_line(s)),
            HostEvent::Warning(s) => format!("WARNING {}", one_line(s)),
            HostEvent::Ready => "READY".to_string(),
            HostEvent::Stopped => "STOPPED".to_string(),
        };
        format!("{PREFIX}{body}")
    }

    pub fn parse(line: &str) -> Option<Self> {
        let body = line.trim_end_matches(['\r', '\n']).strip_prefix(PREFIX)?;
        let (kind, rest) = body.split_once(' ').unwrap_or((body, ""));
        match kind {
            "STATUS" => Some(HostEvent::Status(rest.to_string())),
            "LINK" if !rest.is_empty() => Some(HostEvent::Link(rest.to_string())),
            "GUEST_CONNECTED" => Some(HostEvent::GuestConnected),
            "PLAYER" => {
                let mut it = rest.splitn(3, ' ');
                let slot = it.next()?.parse().ok()?;
                let steam = it.next()?.parse().ok()?;
                let name = it.next().unwrap_or("").to_string();
                Some(HostEvent::Player { slot, steam, name })
            }
            "INVITED" => Some(HostEvent::Invited(rest.trim().parse().ok()?)),
            "PAD" => {
                let mut it = rest.split_whitespace();
                Some(HostEvent::Pad {
                    slot: it.next()?.parse().ok()?,
                    steam: it.next()?.parse().ok()?,
                    guest: it.next()?.parse().ok()?,
                })
            }
            "FRIENDS" => Some(HostEvent::Friends(serde_json::from_str(rest).ok()?)),
            "ERROR" => Some(HostEvent::Error(rest.to_string())),
            "WARNING" if !rest.is_empty() => Some(HostEvent::Warning(rest.to_string())),
            "MOTION_DISABLED" => Some(HostEvent::MotionDisabled),
            "READY" => Some(HostEvent::Ready),
            "STOPPED" => Some(HostEvent::Stopped),
            _ => None,
        }
    }
}

impl HostCommand {
    pub fn to_line(self) -> String {
        match self {
            HostCommand::AddLink => "ADD".to_string(),
            HostCommand::Invite(steam) => format!("INVITE {steam}"),
            HostCommand::ShowInviteUi => "INVITE_UI".to_string(),
            HostCommand::SetMotion(on) => format!("MOTION {}", u8::from(on)),
            HostCommand::Stop => "STOP".to_string(),
            HostCommand::SwapPads(a, b) => format!("SWAP_PAD {a} {b}"),
            HostCommand::SetInput(kind, on) => {
                let k = match kind {
                    InputKind::Keyboard => "KBD",
                    InputKind::Mouse => "MOUSE",
                    InputKind::Controller => "CTRL",
                };
                format!("{k} {}", u8::from(on))
            }
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        let mut it = line.split_whitespace();
        let kind = it.next()?.to_ascii_uppercase();
        let on = || it.clone().next().map(|v| v == "1");
        match kind.as_str() {
            "ADD" => Some(HostCommand::AddLink),
            "INVITE" => Some(HostCommand::Invite(it.clone().next()?.parse().ok()?)),
            "INVITE_UI" => Some(HostCommand::ShowInviteUi),
            "STOP" => Some(HostCommand::Stop),
            "SWAP_PAD" => {
                let a = it.next()?.parse().ok()?;
                let b = it.next()?.parse().ok()?;
                Some(HostCommand::SwapPads(a, b))
            }
            "KBD" => Some(HostCommand::SetInput(InputKind::Keyboard, on()?)),
            "MOUSE" => Some(HostCommand::SetInput(InputKind::Mouse, on()?)),
            "MOTION" => Some(HostCommand::SetMotion(on()?)),
            "CTRL" => Some(HostCommand::SetInput(InputKind::Controller, on()?)),
            _ => None,
        }
    }
}

/// A running session host process. Dropping it ends the session.
pub struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    /// Disconnects when the host process exits.
    pub events: Receiver<HostEvent>,
}

/// Command line of the session host process (see the hidden flags in `main.rs`).
pub(crate) fn host_args(
    appid: u32,
    desktop_stream: bool,
    launcher: Option<u32>,
    inputs: GuestInputs,
    bitrate_mbps: u32,
) -> Vec<String> {
    let mut args = vec![
        "--host-session".to_string(),
        appid.to_string(),
        "--bitrate".to_string(),
        bitrate_mbps.to_string(),
    ];
    if desktop_stream {
        args.push("--desktop-stream".into());
    }
    if let Some(pid) = launcher {
        args.push("--launcher-pid".into());
        args.push(pid.to_string());
    }
    for (allowed, flag) in [
        (inputs.keyboard, "--no-keyboard"),
        (inputs.mouse, "--no-mouse"),
        (inputs.controller, "--no-controller"),
    ] {
        if !allowed {
            args.push(flag.into());
        }
    }
    args
}

impl Session {
    /// `bitrate_mbps` is the host bitrate per guest for this session; 0 keeps Steam's setting.
    /// `launcher` is the overlay launcher's PID, for the host to check Steam captures the game.
    pub fn start(
        appid: u32,
        desktop_stream: bool,
        launcher: Option<u32>,
        inputs: GuestInputs,
        bitrate_mbps: u32,
    ) -> Result<Self> {
        let exe = std::env::current_exe().context("current_exe")?;
        let mut cmd = Command::new(exe);
        cmd.args(host_args(
            appid,
            desktop_stream,
            launcher,
            inputs,
            bitrate_mbps,
        ));
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = cmd.spawn().context(tr(
            "Could not start the Remote Play session host",
            "Nie udało się uruchomić hosta sesji Remote Play",
        ))?;
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().context("session host has no stdout")?;

        let (tx, events) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Some(ev) = HostEvent::parse(&line)
                    && tx.send(ev).is_err()
                {
                    break;
                }
            }
        });

        Ok(Self {
            child,
            stdin,
            events,
        })
    }

    pub fn send(&mut self, cmd: HostCommand) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = writeln!(stdin, "{}", cmd.to_line());
            let _ = stdin.flush();
        }
    }

    /// Ask the host to disband the group, then make sure the process is gone.
    pub fn stop(&mut self) {
        self.send(HostCommand::Stop);
        self.stdin = None; // EOF also tells the host to tear down
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_roundtrip() {
        let events = [
            HostEvent::Status("Creating the group".into()),
            HostEvent::Link("https://s.team/remoteplay/connect/abc".into()),
            HostEvent::MotionDisabled,
            HostEvent::GuestConnected,
            HostEvent::Player {
                slot: 2,
                steam: 76561198000000001,
                name: "Player 2".into(),
            },
            HostEvent::Invited(76561198000000002),
            HostEvent::Pad {
                slot: 1,
                steam: 76561198000000001,
                guest: 0,
            },
            HostEvent::Pad {
                slot: 3,
                steam: 0,
                guest: 2,
            },
            HostEvent::Friends(vec![
                FriendState {
                    steam: 76561198000000003,
                    name: "Zosia \"Z\"\nnew line".into(),
                    presence: Presence::InGame(620),
                },
                FriendState {
                    steam: 76561198000000004,
                    name: String::new(),
                    presence: Presence::Offline,
                },
            ]),
            HostEvent::Friends(Vec::new()),
            HostEvent::Error("Steam is not running".into()),
            HostEvent::Warning("Remote Play is turned off in Steam.".into()),
            HostEvent::Ready,
            HostEvent::Stopped,
        ];
        for ev in events {
            assert_eq!(HostEvent::parse(&ev.to_line()), Some(ev));
        }
    }

    #[test]
    fn event_parse_ignores_log_noise() {
        assert_eq!(HostEvent::parse("LINK https://s.team/x"), None);
        assert_eq!(HostEvent::parse("rpt: something happened"), None);
        assert_eq!(HostEvent::parse("@RPT LINK"), None);
        assert_eq!(HostEvent::parse("@RPT WHATEVER 1"), None);
        assert_eq!(HostEvent::parse("@RPT INVITED"), None);
        assert_eq!(HostEvent::parse("@RPT INVITED bob"), None);
        assert_eq!(HostEvent::parse("@RPT FRIENDS"), None);
        assert_eq!(HostEvent::parse("@RPT FRIENDS [{\"steam\":1}]"), None);
    }

    #[test]
    fn event_is_always_one_line() {
        let line = HostEvent::Error("a\r\nb".into()).to_line();
        assert!(!line.contains('\n') && !line.contains('\r'));
    }

    #[test]
    fn command_roundtrip() {
        let cmds = [
            HostCommand::AddLink,
            HostCommand::Invite(76561198000000002),
            HostCommand::ShowInviteUi,
            HostCommand::Stop,
            HostCommand::SetMotion(true),
            HostCommand::SetMotion(false),
            HostCommand::SetInput(InputKind::Keyboard, true),
            HostCommand::SetInput(InputKind::Mouse, false),
            HostCommand::SetInput(InputKind::Controller, true),
            HostCommand::SwapPads(0, 1),
            HostCommand::SwapPads(3, 2),
        ];
        for cmd in cmds {
            assert_eq!(HostCommand::parse(&cmd.to_line()), Some(cmd));
        }
        assert_eq!(HostCommand::parse("KBD"), None);
        assert_eq!(HostCommand::parse("INVITE"), None);
        assert_eq!(HostCommand::parse("INVITE friend"), None);
        assert_eq!(HostCommand::parse("nonsense 1"), None);
        assert_eq!(HostCommand::parse("SWAP_PAD 1"), None);
        assert_eq!(HostCommand::parse("SWAP_PAD -1 2"), None);
    }
}
