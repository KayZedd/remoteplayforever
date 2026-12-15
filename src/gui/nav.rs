//! Moving through the library without a mouse: arrow keys and a gamepad (XInput).

/// A move in the library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Up,
    Down,
    Left,
    Right,
}

impl Dir {
    pub fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "up" => Self::Up,
            "down" => Self::Down,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => return None,
        })
    }
}

/// The item a move lands on among `len` items laid out `columns` per row (1 for a list).
/// With nothing selected the first item is picked; moves past an edge stay put, except
/// Down on the row above a short last row, which lands on the last item.
pub fn step(current: Option<usize>, len: usize, columns: usize, dir: Dir) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(ix) = current.filter(|ix| *ix < len) else {
        return Some(0);
    };
    let columns = columns.max(1);
    Some(match dir {
        Dir::Left if columns > 1 && ix % columns > 0 => ix - 1,
        Dir::Right if columns > 1 && ix % columns < columns - 1 && ix + 1 < len => ix + 1,
        Dir::Up => ix.checked_sub(columns).unwrap_or(ix),
        Dir::Down if ix + columns < len => ix + columns,
        Dir::Down if ix / columns < (len - 1) / columns => len - 1,
        _ => ix,
    })
}

/// How many items share the first row, from their top edges in layout order.
pub fn columns(tops: impl IntoIterator<Item = f32>) -> usize {
    let mut tops = tops.into_iter();
    let Some(first) = tops.next() else {
        return 1;
    };
    1 + tops.take_while(|top| (top - first).abs() < 1.0).count()
}

/// What the pad asks for, one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadInput {
    Move(Dir),
    /// A: launch the selected game.
    Confirm,
    /// B: back to the library, or clear the selection.
    Back,
}

const DPAD_UP: u16 = 0x0001;
const DPAD_DOWN: u16 = 0x0002;
const DPAD_LEFT: u16 = 0x0004;
const DPAD_RIGHT: u16 = 0x0008;
const BUTTON_A: u16 = 0x1000;
const BUTTON_B: u16 = 0x2000;
/// About half of the left stick's travel.
const STICK_THRESHOLD: i16 = 16_000;

/// Read one XInput state: buttons first, then the D-pad, then the left stick.
pub fn pad_input(buttons: u16, stick_x: i16, stick_y: i16) -> Option<PadInput> {
    let pressed = |bit| buttons & bit != 0;
    if pressed(BUTTON_A) {
        return Some(PadInput::Confirm);
    }
    if pressed(BUTTON_B) {
        return Some(PadInput::Back);
    }
    let dir = if pressed(DPAD_UP) || stick_y > STICK_THRESHOLD {
        Dir::Up
    } else if pressed(DPAD_DOWN) || stick_y < -STICK_THRESHOLD {
        Dir::Down
    } else if pressed(DPAD_LEFT) || stick_x < -STICK_THRESHOLD {
        Dir::Left
    } else if pressed(DPAD_RIGHT) || stick_x > STICK_THRESHOLD {
        Dir::Right
    } else {
        return None;
    };
    Some(PadInput::Move(dir))
}

/// First repeat of a held direction, then every [`REPEAT_MS`].
const REPEAT_DELAY_MS: u64 = 400;
const REPEAT_MS: u64 = 130;

/// Turns polled pad states into presses: once when an input starts, then repeats while a
/// direction is held. Buttons do not repeat.
#[derive(Default)]
pub struct PadNav {
    held: Option<PadInput>,
    next_repeat: u64,
}

impl PadNav {
    pub fn update(&mut self, input: Option<PadInput>, now_ms: u64) -> Option<PadInput> {
        if input != self.held {
            self.held = input;
            self.next_repeat = now_ms + REPEAT_DELAY_MS;
            return input;
        }
        match input {
            Some(PadInput::Move(_)) if now_ms >= self.next_repeat => {
                self.next_repeat = now_ms + REPEAT_MS;
                input
            }
            _ => None,
        }
    }
}

/// Whether the pad drives the library: the window is in front, no session runs (Steam
/// hands guests' controllers to the host as XInput pads, and their presses are not ours)
/// and no text field holds the keyboard.
pub fn pad_listens(window_active: bool, session: bool, field_focused: bool) -> bool {
    window_active && !session && !field_focused
}

/// XInput slots.
const PAD_SLOTS: usize = 4;
/// How often an empty slot is asked again: XInput is slow to answer for a missing pad.
const PROBE_MS: u64 = 2_000;

/// Reads XInput, asking empty slots only every [`PROBE_MS`].
#[derive(Default)]
pub struct PadReader {
    connected: [bool; PAD_SLOTS],
    next_probe: u64,
}

impl PadReader {
    /// The input of the first connected pad that has one. `state` reads a slot as
    /// (buttons, left stick x, left stick y), `None` when no pad is there.
    pub fn read_with(
        &mut self,
        now_ms: u64,
        mut state: impl FnMut(u32) -> Option<(u16, i16, i16)>,
    ) -> Option<PadInput> {
        let probe = now_ms >= self.next_probe;
        if probe {
            self.next_probe = now_ms + PROBE_MS;
        }
        let mut input = None;
        for (slot, connected) in (0u32..).zip(self.connected.iter_mut()) {
            if !*connected && !probe {
                continue;
            }
            let read = state(slot);
            *connected = read.is_some();
            if input.is_none() {
                input = read.and_then(|(buttons, lx, ly)| pad_input(buttons, lx, ly));
            }
        }
        input
    }

    /// [`PadReader::read_with`] on the real XInput.
    pub fn read(&mut self, now_ms: u64) -> Option<PadInput> {
        self.read_with(now_ms, xinput_state)
    }
}

#[cfg(windows)]
fn xinput_state(slot: u32) -> Option<(u16, i16, i16)> {
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    // SAFETY: XInputGetState writes a whole XINPUT_STATE into the zeroed value.
    let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
    if unsafe { XInputGetState(slot, &mut state) } != 0 {
        return None;
    }
    let pad = state.Gamepad;
    Some((pad.wButtons, pad.sThumbLX, pad.sThumbLY))
}

#[cfg(not(windows))]
fn xinput_state(_slot: u32) -> Option<(u16, i16, i16)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_pad_is_ignored_in_a_session_in_a_text_field_or_behind_other_windows() {
        assert!(pad_listens(true, false, false));
        assert!(!pad_listens(false, false, false));
        assert!(!pad_listens(true, true, false));
        assert!(!pad_listens(true, false, true));
    }

    #[test]
    fn empty_slots_are_asked_again_only_every_probe_interval() {
        let mut reader = PadReader::default();
        let mut asked = Vec::new();
        let read = |reader: &mut PadReader, now: u64, asked: &mut Vec<u32>| {
            reader.read_with(now, |slot| {
                asked.push(slot);
                (slot == 1).then_some((BUTTON_A, 0, 0))
            })
        };
        assert_eq!(read(&mut reader, 0, &mut asked), Some(PadInput::Confirm));
        assert_eq!(asked, [0, 1, 2, 3]);
        asked.clear();
        assert_eq!(read(&mut reader, 50, &mut asked), Some(PadInput::Confirm));
        assert_eq!(asked, [1], "only the connected pad between probes");
        asked.clear();
        read(&mut reader, PROBE_MS, &mut asked);
        assert_eq!(asked, [0, 1, 2, 3]);
    }

    #[test]
    fn grid_moves_stay_inside_rows_and_the_list() {
        // 7 items, 3 per row: 0 1 2 / 3 4 5 / 6
        let go = |ix, dir| step(Some(ix), 7, 3, dir);
        assert_eq!(go(0, Dir::Left), Some(0));
        assert_eq!(go(2, Dir::Right), Some(2));
        assert_eq!(go(3, Dir::Left), Some(3));
        assert_eq!(go(4, Dir::Right), Some(5));
        assert_eq!(go(1, Dir::Up), Some(1));
        assert_eq!(go(4, Dir::Up), Some(1));
        assert_eq!(go(1, Dir::Down), Some(4));
        assert_eq!(go(5, Dir::Down), Some(6));
        assert_eq!(go(6, Dir::Down), Some(6));
        assert_eq!(go(6, Dir::Right), Some(6));
    }

    #[test]
    fn list_moves_go_one_by_one_and_start_at_the_top() {
        assert_eq!(step(None, 3, 1, Dir::Down), Some(0));
        assert_eq!(step(Some(9), 3, 1, Dir::Up), Some(0));
        assert_eq!(step(Some(0), 3, 1, Dir::Down), Some(1));
        assert_eq!(step(Some(2), 3, 1, Dir::Down), Some(2));
        assert_eq!(step(Some(1), 3, 1, Dir::Left), Some(1));
        assert_eq!(step(Some(1), 3, 0, Dir::Up), Some(0));
        assert_eq!(step(None, 0, 3, Dir::Down), None);
    }

    #[test]
    fn columns_count_the_first_row() {
        assert_eq!(columns([4.0, 4.0, 4.4, 250.0, 250.0]), 3);
        assert_eq!(columns([4.0, 40.0]), 1);
        assert_eq!(columns(std::iter::empty()), 1);
    }

    #[test]
    fn pad_buttons_win_over_the_dpad_and_the_stick_needs_a_real_push() {
        assert_eq!(pad_input(BUTTON_A | DPAD_UP, 0, 0), Some(PadInput::Confirm));
        assert_eq!(pad_input(BUTTON_B, 0, 0), Some(PadInput::Back));
        assert_eq!(pad_input(DPAD_LEFT, 0, 0), Some(PadInput::Move(Dir::Left)));
        assert_eq!(pad_input(0, 0, 30_000), Some(PadInput::Move(Dir::Up)));
        assert_eq!(pad_input(0, 0, -30_000), Some(PadInput::Move(Dir::Down)));
        assert_eq!(pad_input(0, 30_000, 0), Some(PadInput::Move(Dir::Right)));
        assert_eq!(pad_input(0, 8_000, -8_000), None);
    }

    #[test]
    fn a_held_direction_repeats_after_a_delay_and_buttons_fire_once() {
        let right = Some(PadInput::Move(Dir::Right));
        let mut nav = PadNav::default();
        assert_eq!(nav.update(right, 0), right);
        assert_eq!(nav.update(right, 100), None);
        assert_eq!(nav.update(right, 400), right);
        assert_eq!(nav.update(right, 450), None);
        assert_eq!(nav.update(right, 530), right);
        assert_eq!(nav.update(None, 600), None);
        assert_eq!(nav.update(right, 650), right);

        let confirm = Some(PadInput::Confirm);
        assert_eq!(nav.update(confirm, 700), confirm);
        assert_eq!(nav.update(confirm, 2_000), None);
        assert_eq!(nav.update(None, 2_050), None);
        assert_eq!(nav.update(confirm, 2_100), confirm);
    }
}
