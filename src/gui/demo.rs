//! `--demo`: made-up games and a played-back session, to try the window without Steam or real games.
//! Nothing here touches the disk, Steam or the settings file.

use crate::config::{Config, RecentGame, format_utc};
use crate::i18n::tr;
use crate::runner::{ActiveLaunch, LaunchPlan};
use crate::session::{FriendState, HostEvent, Presence};
use crate::steam::{Friend, STEAM_ID_BASE, SteamApp};
use std::path::PathBuf;
use std::time::Duration;

const STEAM_COMMON: &str = r"C:\Program Files (x86)\Steam\steamapps\common";

/// (name, AppID, folder, executable). Invented titles and ids.
const STEAM_GAMES: [(&str, u32, &str, &str); 9] = [
    (
        "Ashfall Rally",
        3_100_010,
        "Ashfall Rally",
        "AshfallRally.exe",
    ),
    (
        "Brickyard Brawlers",
        3_100_020,
        "Brickyard Brawlers",
        "Brawlers.exe",
    ),
    ("Cosmic Couch Kart", 3_100_030, "CosmicCouchKart", "CCK.exe"),
    (
        "Deep Shelf Diner",
        3_100_040,
        "Deep Shelf Diner",
        "DinerGame.exe",
    ),
    ("Fjord Fishers", 3_100_050, "FjordFishers", "Fjord.exe"),
    (
        "Hollow Lantern Co-op",
        3_100_060,
        "Hollow Lantern",
        "HollowLantern.exe",
    ),
    (
        "Pixel Parcel Post",
        3_100_070,
        "PixelParcelPost",
        "ParcelPost.exe",
    ),
    ("Tandem Towers", 3_100_080, "Tandem Towers", "Tandem.exe"),
    (
        "Volt Volley",
        3_100_090,
        "VoltVolley",
        "Binaries\\Win64\\VoltVolley.exe",
    ),
];

/// Games added by path, not from Steam: (name, path, args).
const OTHER_GAMES: [(&str, &str, &str); 3] = [
    ("RetroArch", r"C:\Emulators\RetroArch\retroarch.exe", "-f"),
    (
        "Moonbase Mayhem",
        r"D:\Games\Moonbase Mayhem\mayhem.exe",
        "",
    ),
    (
        "Sledge Party",
        r"D:\itch\sledge-party\SledgeParty.exe",
        "--windowed",
    ),
];

/// Recently played, newest first: (name, hours ago). Steam names reuse their Steam entry.
const RECENT: [(&str, u64); 4] = [
    ("Cosmic Couch Kart", 2),
    ("RetroArch", 26),
    ("Hollow Lantern Co-op", 75),
    ("Moonbase Mayhem", 340),
];

/// The made-up library: installed Steam games and the recent list, dated back from `now` (Unix seconds).
pub fn library(now: u64) -> (Vec<SteamApp>, Vec<RecentGame>) {
    let steam: Vec<SteamApp> = STEAM_GAMES
        .iter()
        .map(|(name, appid, folder, exe)| {
            let install_dir = PathBuf::from(format!(r"{STEAM_COMMON}\{folder}"));
            SteamApp {
                appid: *appid,
                name: (*name).into(),
                executable: Some(PathBuf::from(format!(r"{}\{exe}", install_dir.display()))),
                install_dir,
            }
        })
        .collect();

    let recent = RECENT
        .iter()
        .map(|(name, hours)| {
            let (path, args) = match steam.iter().find(|a| a.name == *name) {
                Some(app) => (app.executable.clone().unwrap_or_default(), ""),
                None => {
                    let (_, path, args) = OTHER_GAMES
                        .iter()
                        .find(|(n, ..)| n == name)
                        .expect("every recent demo game is listed");
                    (PathBuf::from(path), *args)
                }
            };
            RecentGame {
                name: (*name).into(),
                path,
                args: args.split_whitespace().map(String::from).collect(),
                last_played: format_utc(now.saturating_sub(hours * 3600)),
            }
        })
        .collect();
    (steam, recent)
}

/// The demo's config: the user's settings with the made-up recent list, marked read-only so the
/// real settings file keeps the real list. Returns the made-up Steam games too.
pub fn config(mut config: Config, now: u64) -> (Config, Vec<SteamApp>) {
    let (steam, recent) = library(now);
    config.recent_games = recent;
    config.recent_games.extend(unplayed_others());
    // Scripted invitations must not overwrite the user’s clipboard.
    config.copy_link_automatically = false;
    config.read_only = true;
    (config, steam)
}

/// Every executable in the made-up library, including the added games that were never played.
pub fn paths() -> Vec<PathBuf> {
    let (steam, _) = library(0);
    steam
        .into_iter()
        .filter_map(|a| a.executable)
        .chain(OTHER_GAMES.iter().map(|(_, p, _)| PathBuf::from(p)))
        .collect()
}

/// The added games that are not in the recent list, so the "Other" filter shows more than history.
pub fn unplayed_others() -> Vec<RecentGame> {
    OTHER_GAMES
        .iter()
        .filter(|(name, ..)| !RECENT.iter().any(|(n, _)| n == name))
        .map(|(name, path, args)| RecentGame {
            name: (*name).into(),
            path: PathBuf::from(path),
            args: args.split_whitespace().map(String::from).collect(),
            last_played: String::new(),
        })
        .collect()
}

/// Made-up Steam friends, as the list read from disk: names only.
pub fn friends() -> Vec<Friend> {
    friend_states()
        .into_iter()
        .map(|f| Friend {
            steam: f.steam,
            name: f.name,
            avatar: None,
            presence: None,
        })
        .collect()
}

/// The same friends as the session host reports them, with presence.
/// The demo host's SteamID64, for its own pad.
pub const HOST_STEAM: u64 = 7;

fn friend_states() -> Vec<FriendState> {
    let presences = [
        Presence::Online,
        Presence::Offline,
        Presence::InGame(3_100_010),
        Presence::Away,
        Presence::Online,
        Presence::Offline,
    ];
    ["Bartek", "Igor", "Marta", "Ola", "Szymon", "Zosia"]
        .iter()
        .zip(presences)
        .zip(100..)
        .map(|((name, presence), id)| FriendState {
            steam: STEAM_ID_BASE + id,
            name: (*name).into(),
            presence,
        })
        .collect()
}

fn link(n: u32) -> String {
    format!("https://s.team/remoteplay/connect/demo-{n}")
}

/// A session that goes through the real host's steps, then two guests join.
pub fn launch(plan: LaunchPlan, game_name: String) -> ActiveLaunch {
    let s = Duration::from_millis;
    let script = vec![
        (
            s(300),
            HostEvent::Status(
                tr(
                    "Connecting to the Steam client...",
                    "Łączenie z klientem Steam...",
                )
                .into(),
            ),
        ),
        (
            s(700),
            HostEvent::Status(
                tr(
                    "Creating the Remote Play Together group...",
                    "Tworzenie grupy Remote Play Together...",
                )
                .into(),
            ),
        ),
        (
            s(700),
            HostEvent::Status(
                tr(
                    "Creating the invite link...",
                    "Tworzenie linku zaproszenia...",
                )
                .into(),
            ),
        ),
        (
            s(100),
            HostEvent::Friends(crate::steam_friends::sorted(friend_states())),
        ),
        (s(0), HostEvent::Ready),
        (s(500), HostEvent::Link(link(1))),
        (s(4000), HostEvent::GuestConnected),
        (
            s(500),
            HostEvent::Player {
                slot: 1,
                steam: 0,
                name: "Ala".into(),
            },
        ),
        (
            s(3000),
            HostEvent::Player {
                slot: 2,
                steam: 0,
                name: "Kuba".into(),
            },
        ),
        (
            s(0),
            HostEvent::Pad {
                slot: 0,
                steam: HOST_STEAM,
                guest: 0,
            },
        ),
        (
            s(0),
            HostEvent::Pad {
                slot: 1,
                steam: 0,
                guest: 1,
            },
        ),
        (
            s(0),
            HostEvent::Pad {
                slot: 2,
                steam: 0,
                guest: 2,
            },
        ),
    ];
    ActiveLaunch::scripted(plan, game_name, script, |n| link(n + 1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::library::{Filter, Source, build_entries, count};
    // The window toolkit's glob export carries its own `test` macro; keep the standard one.
    use std::prelude::v1::test;

    fn entries() -> Vec<crate::gui::library::Entry> {
        let (steam, mut recent) = library(1_800_000_000);
        recent.extend(unplayed_others());
        let known = paths();
        build_entries(&recent, &steam, |p| known.iter().any(|k| k == p))
    }

    #[test]
    fn the_demo_config_is_never_saved() {
        let real = Config {
            stream_bitrate_mbps: 30,
            ..Config::default()
        };
        let (cfg, steam) = config(real, 1_800_000_000);
        assert!(cfg.read_only);
        assert!(!cfg.copy_link_automatically);
        assert_eq!(cfg.stream_bitrate_mbps, 30);
        let (made_up_steam, mut made_up_recent) = library(1_800_000_000);
        made_up_recent.extend(unplayed_others());
        assert_eq!(cfg.recent_games, made_up_recent);
        assert_eq!(steam, made_up_steam);
    }

    #[test]
    fn every_filter_has_games() {
        let entries = entries();
        assert_eq!(
            count(&entries, Filter::All),
            STEAM_GAMES.len() + OTHER_GAMES.len()
        );
        assert_eq!(count(&entries, Filter::Recent), RECENT.len());
        assert_eq!(count(&entries, Filter::Steam), STEAM_GAMES.len());
        assert_eq!(count(&entries, Filter::Custom), OTHER_GAMES.len());
    }

    #[test]
    fn recent_steam_games_keep_their_appid_and_come_first_newest_first() {
        let entries = entries();
        let names: Vec<&str> = entries
            .iter()
            .take(RECENT.len())
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names, RECENT.map(|(n, _)| n));
        assert_eq!(entries[0].source, Source::Steam { appid: 3_100_030 });
        assert_eq!(entries[0].last_played.as_deref(), Some("2027-01-15 06:00"));
    }

    #[test]
    fn demo_friends_are_named_with_distinct_steam_ids() {
        let friends = friends();
        assert!(friends.len() > 3);
        let mut ids: Vec<u64> = friends.iter().map(|f| f.steam).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), friends.len());
        assert!(
            friends
                .iter()
                .all(|f| f.steam > STEAM_ID_BASE && !f.name.is_empty())
        );
    }

    #[test]
    fn appids_are_unique() {
        let mut ids: Vec<u32> = STEAM_GAMES.iter().map(|g| g.1).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), STEAM_GAMES.len());
    }
}
