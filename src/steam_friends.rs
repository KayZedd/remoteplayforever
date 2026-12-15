//! The signed-in user's friends through Steam's public `ISteamFriends` interface, read by the
//! session host (which is attached to the Steam client anyway). Unlike `localconfig.vdf`, which
//! caches names of anyone the client has seen, this is the real friend list, with presence.
//!
//! Layouts are from the Steamworks SDK (`SteamClient019`, `SteamFriends017`). Every call is
//! checked where it can be: a list that does not look right is dropped, and the window keeps
//! the list it read from disk.

use crate::session::{FriendState, Presence};
use crate::steam::vfn;
use std::ffi::{CStr, c_char, c_void};

/// `ISteamClient::GetISteamFriends(HSteamUser, HSteamPipe, const char *version)`.
const CLIENT_GET_FRIENDS: usize = 8;
const FRIENDS_VERSION: &CStr = c"SteamFriends017";

// ISteamFriends017 slots.
const GET_FRIEND_COUNT: usize = 3;
const GET_FRIEND_BY_INDEX: usize = 4;
const GET_FRIEND_PERSONA_STATE: usize = 6;
const GET_FRIEND_PERSONA_NAME: usize = 7;
const GET_FRIEND_GAME_PLAYED: usize = 8;

/// `k_EFriendFlagImmediate`: regular friends, not blocked users, requests or clan members.
const FRIEND_FLAG_IMMEDIATE: i32 = 0x04;
/// No account has more friends than this; a larger count means the call went wrong.
const MAX_FRIENDS: i32 = 4000;
/// High 32 bits of an individual account's SteamID64 in the public universe.
pub const INDIVIDUAL_ACCOUNT_HIGH: u64 = 0x0110_0001;

/// `FriendGameInfo_t`: CGameID, game IP, game port, query port, lobby SteamID (24 bytes).
#[repr(C)]
#[derive(Default)]
struct FriendGameInfo {
    game_id: u64,
    game_ip: u32,
    game_port: u16,
    query_port: u16,
    lobby: u64,
}

type CountFn = unsafe extern "C" fn(*mut c_void, i32) -> i32;
// MSVC returns a class (CSteamID) from a member function through a hidden pointer that comes
// right after `this`, and hands the same pointer back.
type ByIndexFn = unsafe extern "C" fn(*mut c_void, *mut u64, i32, i32) -> *mut u64;
type StateFn = unsafe extern "C" fn(*mut c_void, u64) -> i32;
type NameFn = unsafe extern "C" fn(*mut c_void, u64) -> *const c_char;
type GamePlayedFn = unsafe extern "C" fn(*mut c_void, u64, *mut FriendGameInfo) -> u8;

pub struct SteamFriends {
    iface: *mut c_void,
}

impl SteamFriends {
    /// # Safety
    /// `client` must be a live `SteamClient019` and `user`/`pipe` its connected user and pipe.
    pub unsafe fn open(client: *mut c_void, user: i32, pipe: i32) -> Option<Self> {
        unsafe {
            let get: unsafe extern "C" fn(*mut c_void, i32, i32, *const c_char) -> *mut c_void =
                std::mem::transmute(vfn(client, CLIENT_GET_FRIENDS));
            let iface = get(client, user, pipe, FRIENDS_VERSION.as_ptr());
            (!iface.is_null()).then_some(Self { iface })
        }
    }

    /// The friend list, best first (see [`sorted`]). `None` when Steam's answers do not add up.
    pub fn list(&self) -> Option<Vec<FriendState>> {
        unsafe {
            let count: CountFn = std::mem::transmute(vfn(self.iface, GET_FRIEND_COUNT));
            let by_index: ByIndexFn = std::mem::transmute(vfn(self.iface, GET_FRIEND_BY_INDEX));
            let state: StateFn = std::mem::transmute(vfn(self.iface, GET_FRIEND_PERSONA_STATE));
            let name: NameFn = std::mem::transmute(vfn(self.iface, GET_FRIEND_PERSONA_NAME));
            let played: GamePlayedFn = std::mem::transmute(vfn(self.iface, GET_FRIEND_GAME_PLAYED));

            let n = count(self.iface, FRIEND_FLAG_IMMEDIATE);
            if !(0..=MAX_FRIENDS).contains(&n) {
                return None;
            }
            let mut out = Vec::with_capacity(n as usize);
            for i in 0..n {
                let mut id = 0u64;
                let back = by_index(self.iface, &mut id, i, FRIEND_FLAG_IMMEDIATE);
                if !std::ptr::eq(back, &raw mut id) || !is_individual(id) {
                    return None;
                }
                let raw = name(self.iface, id);
                let name = if raw.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr(raw).to_string_lossy().into_owned()
                };
                let mut game = FriendGameInfo::default();
                let game_id = (played(self.iface, id, &mut game) != 0).then_some(game.game_id);
                out.push(FriendState {
                    steam: id,
                    name,
                    presence: presence(state(self.iface, id), game_id),
                });
            }
            Some(sorted(out))
        }
    }
}

/// Whether `id` is an individual account's SteamID64.
pub fn is_individual(id: u64) -> bool {
    id >> 32 == INDIVIDUAL_ACCOUNT_HIGH
}

/// `EPersonaState` plus the game the friend plays (a CGameID), as one presence.
pub fn presence(persona_state: i32, game: Option<u64>) -> Presence {
    if persona_state == 0 {
        return Presence::Offline;
    }
    if let Some(game_id) = game {
        // CGameID: AppID in the low 24 bits, type in the next 8; 0 is a Steam app.
        let kind = (game_id >> 24) & 0xFF;
        let appid = if kind == 0 {
            (game_id & 0xFF_FFFF) as u32
        } else {
            0
        };
        return Presence::InGame(appid);
    }
    match persona_state {
        3 | 4 => Presence::Away,
        _ => Presence::Online,
    }
}

/// In game first, then online, away and offline; by name inside each group.
pub fn sorted(mut friends: Vec<FriendState>) -> Vec<FriendState> {
    friends.sort_by_cached_key(|f| (rank(f.presence), f.name.to_lowercase()));
    friends
}

pub fn rank(presence: Presence) -> u8 {
    match presence {
        Presence::InGame(_) => 0,
        Presence::Online => 1,
        Presence::Away => 2,
        Presence::Offline => 3,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_follows_state_and_game() {
        assert_eq!(presence(0, Some(620)), Presence::Offline);
        assert_eq!(presence(1, None), Presence::Online);
        assert_eq!(presence(2, None), Presence::Online);
        assert_eq!(presence(3, None), Presence::Away);
        assert_eq!(presence(4, None), Presence::Away);
        assert_eq!(presence(6, None), Presence::Online);
        assert_eq!(presence(1, Some(620)), Presence::InGame(620));
        // A non-Steam shortcut: type 2 in bits 24..32.
        assert_eq!(
            presence(3, Some((0x8123_4567 << 32) | (2 << 24) | 7)),
            Presence::InGame(0)
        );
    }

    #[test]
    fn only_individual_accounts_pass() {
        assert!(is_individual(76_561_198_000_000_001));
        assert!(!is_individual(0));
        assert!(!is_individual(103_582_791_429_521_408)); // a Steam group
    }

    #[test]
    fn friends_sort_by_presence_then_name() {
        let f = |name: &str, presence| FriendState {
            steam: 1,
            name: name.into(),
            presence,
        };
        let names: Vec<String> = sorted(vec![
            f("zed", Presence::Offline),
            f("Ala", Presence::Away),
            f("bob", Presence::Online),
            f("Ann", Presence::Online),
            f("Max", Presence::InGame(10)),
        ])
        .into_iter()
        .map(|f| f.name)
        .collect();
        assert_eq!(names, ["Max", "Ann", "bob", "Ala", "zed"]);
    }

    #[test]
    fn game_info_matches_the_sdk_layout() {
        assert_eq!(std::mem::size_of::<FriendGameInfo>(), 24);
    }
}
