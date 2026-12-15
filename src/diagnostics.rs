//! The "Copy diagnostic report" text: versions, Steam state, the settings that change a
//! session, the last vtable scan, the end of Steam's `streaming_log.txt` and the end of
//! `launch.log`, with personal bits masked.

use std::path::Path;

use crate::config::Config;

/// Lines of `launch.log` the report ends with.
const LOG_TAIL_LINES: usize = 120;
/// Lines of Steam's own streaming log the report carries.
const STREAM_LOG_TAIL_LINES: usize = 60;
/// The log line naming the Remote Play methods the last session host found.
const SCAN_MARKER: &str = "rpt: Remote Play methods in this Steam build:";

/// What the report says about the machine, gathered by [`collect`].
pub struct Facts {
    pub windows: String,
    pub steam_path: Option<String>,
    pub steam_version: Option<String>,
    pub steam_running: bool,
    pub steam_games: usize,
    /// Whether `bin\x86launcher.exe` is there: Steam's overlay starts 32-bit games through
    /// it, so without it a 32-bit game gets no overlay and window-only streaming cannot work.
    /// `None` when Steam was not found.
    pub x86_helper: Option<bool>,
    /// Steam's `logs\streaming_log.txt`, empty when there is none.
    pub stream_log: String,
}

/// The whole report as one block of text for an issue.
pub fn report(facts: &Facts, config: &Config, log: &str, profile: Option<&str>) -> String {
    let yes_no = |b: bool| if b { "yes" } else { "no" };
    let mut out = String::new();
    let mut line = |k: &str, v: &str| out.push_str(&format!("{k}: {v}\n"));
    line("RemotePlayForever", env!("CARGO_PKG_VERSION"));
    line("Windows", &facts.windows);
    line("Steam", facts.steam_path.as_deref().unwrap_or("not found"));
    line(
        "Steam client version",
        facts.steam_version.as_deref().unwrap_or("unknown"),
    );
    line("Steam running", yes_no(facts.steam_running));
    line(
        "Steam 32-bit overlay helper",
        match facts.x86_helper {
            Some(true) => "present",
            Some(false) => "missing (32-bit games get no overlay)",
            None => "unknown",
        },
    );
    line("Installed Steam games", &facts.steam_games.to_string());
    line(
        "Guests",
        &format!(
            "keyboard {}, mouse {}, controller {:?}",
            yes_no(config.guest_keyboard),
            yes_no(config.guest_mouse),
            config.guest_controller_mode
        ),
    );
    line(
        "Bitrate",
        &match config.stream_bitrate_mbps {
            0 => "Steam default".to_string(),
            n => format!("{n} Mbps"),
        },
    );
    line("Picture quality", &format!("{:?}", config.stream_quality));
    line("Window-only stream", yes_no(config.window_stream));
    line("Motion forwarding", yes_no(config.forward_motion));
    line("Games with own settings", &config.games.len().to_string());

    let lines: Vec<&str> = log.lines().collect();
    let tail_start = lines.len().saturating_sub(LOG_TAIL_LINES);
    let scan = lines.iter().rposition(|l| l.contains(SCAN_MARKER));
    out.push_str("\nLast vtable scan: ");
    match scan {
        Some(ix) if ix >= tail_start => out.push_str("in the log below\n"),
        Some(ix) => out.push_str(&format!("{}\n", lines[ix])),
        None => out.push_str("none logged yet\n"),
    }
    let stream: Vec<&str> = facts.stream_log.lines().collect();
    let stream_tail = &stream[stream.len().saturating_sub(STREAM_LOG_TAIL_LINES)..];
    if !stream_tail.is_empty() {
        out.push_str(&format!(
            "\n--- Steam streaming_log.txt, last {} lines ---\n",
            stream_tail.len()
        ));
        for l in stream_tail {
            out.push_str(&mask_network(l));
            out.push('\n');
        }
    }
    out.push_str(&format!(
        "\n--- launch.log, last {} lines ---\n",
        lines.len() - tail_start
    ));
    for l in &lines[tail_start..] {
        out.push_str(l);
        out.push('\n');
    }
    redact(&out, profile)
}

/// Mask what Steam's streaming log says about who is on the other end: IPv4 addresses (guests'
/// public ones among them) and SteamID3s such as `[U:1:12345]`.
pub fn mask_network(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find(|c: char| c.is_ascii_digit() || c == '[') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        if let Some(id3) = rest
            .strip_prefix("[U:1:")
            .and_then(|r| r.find(']').map(|end| &r[..end]))
            .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            out.push_str("<steamid>");
            rest = &rest["[U:1:".len() + id3.len() + 1..];
            continue;
        }
        // A run of digits and dots, taken whole like the SteamID64 scan in `redact`.
        let run = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let token = &rest[..run.max(1)];
        let groups: Vec<&str> = token.trim_end_matches('.').split('.').collect();
        let ipv4 = groups.len() == 4
            && groups
                .iter()
                .all(|g| (1..=3).contains(&g.len()) && g.parse::<u8>().is_ok());
        out.push_str(if ipv4 { "<ip>" } else { token });
        if ipv4 && token.ends_with('.') {
            out.push('.');
        }
        rest = &rest[token.len()..];
    }
    out.push_str(rest);
    out
}

/// Link schemes masked whole: invite links come as `https://s.team/...`, but Steam may hand
/// back other forms and the log has no link worth keeping.
const LINK_SCHEMES: [&str; 3] = ["https://", "http://", "steam://"];

/// Mask the user's profile folder, SteamID64s and links: the report is meant to be pasted in
/// public.
pub fn redact(text: &str, profile: Option<&str>) -> String {
    let mut text = text.to_string();
    if let Some(profile) = profile.filter(|p| p.len() > 3) {
        // Paths logged with `{:?}` have their backslashes doubled; some use forward slashes.
        for form in [
            profile.replace('\\', "\\\\"),
            profile.to_string(),
            profile.replace('\\', "/"),
        ] {
            text = replace_ignore_case(&text, &form, "%USERPROFILE%");
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) =
        rest.find(|c: char| c.is_ascii_digit() || matches!(c.to_ascii_lowercase(), 'h' | 's'))
    {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let is_link = LINK_SCHEMES.iter().any(|scheme| {
            rest.get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        });
        if is_link {
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
                .unwrap_or(rest.len());
            out.push_str("<invite link>");
            rest = &rest[end..];
            continue;
        }
        // A digit run is taken whole, so a longer number never matches by its middle.
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        let token = &rest[..digits.max(1)];
        let steam_id = digits == 17
            && token
                .parse::<u64>()
                .is_ok_and(crate::steam_friends::is_individual);
        out.push_str(if steam_id { "<steamid>" } else { token });
        rest = &rest[token.len()..];
    }
    out.push_str(rest);
    out
}

fn replace_ignore_case(text: &str, needle: &str, with: &str) -> String {
    let lower_text = text.to_lowercase();
    let lower_needle = needle.to_lowercase();
    // Lowercasing can change byte lengths outside ASCII; then only exact matches are masked.
    if lower_text.len() != text.len() || lower_needle.len() != needle.len() {
        return text.replace(needle, with);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (ix, _) in lower_text.match_indices(&lower_needle) {
        out.push_str(&text[last..ix]);
        out.push_str(with);
        last = ix + needle.len();
    }
    out.push_str(&text[last..]);
    out
}

/// Client package manifests, 64-bit client first; older installs only have the 32-bit one.
const CLIENT_MANIFESTS: [&str; 2] = [
    "package/steam_client_win64.manifest",
    "package/steam_client_win32.manifest",
];

/// The installed Steam client's version: a build timestamp, as Steam's bootstrap log names it.
fn installed_client_version(steam: &Path) -> Option<String> {
    CLIENT_MANIFESTS.iter().find_map(|name| {
        let manifest = std::fs::read_to_string(steam.join(name)).ok()?;
        steam_client_version(&manifest)
    })
}

/// The `"version"` value of a Steam client package manifest.
pub fn steam_client_version(manifest: &str) -> Option<String> {
    manifest.lines().find_map(|line| {
        let mut parts = line.split('"').filter(|p| !p.trim().is_empty());
        (parts.next()? == "version").then(|| parts.next().map(str::to_string))?
    })
}

fn windows_version() -> String {
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
    else {
        return "unknown".into();
    };
    let get = |name: &str| key.get_value::<String, _>(name).unwrap_or_default();
    let build = get("CurrentBuild");
    // ProductName still says "Windows 10" on Windows 11; the build number tells them apart.
    let product = match build.parse::<u32>() {
        Ok(b) if b >= 22000 => get("ProductName").replace("Windows 10", "Windows 11"),
        _ => get("ProductName"),
    };
    format!("{product} {} (build {build})", get("DisplayVersion"))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn read_lossy(path: &Path) -> String {
    std::fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default()
}

/// Gather everything and build the report.
pub fn collect(config: &Config, steam_path: Option<&Path>, steam_games: usize) -> String {
    let steam_version = steam_path.and_then(installed_client_version);
    let facts = Facts {
        windows: windows_version(),
        steam_path: steam_path.map(|p| p.display().to_string()),
        steam_version,
        steam_running: crate::steam::active_user() != 0,
        steam_games,
        x86_helper: steam_path.map(|p| p.join("bin").join("x86launcher.exe").is_file()),
        stream_log: steam_path
            .map(|p| read_lossy(&p.join("logs").join("streaming_log.txt")))
            .unwrap_or_default(),
    };
    let log = read_lossy(&crate::runner::get_log_path());
    let profile = std::env::var("USERPROFILE").ok();
    report(&facts, config, &log, profile.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_ids_invite_links_and_the_profile_are_masked() {
        let text = "joined 76561198000000001 at C:\\Users\\Kim\\game.exe\n\
                    link https://s.team/p/ABCD-EFG/HIJKLMNO end\n\
                    appid 1245620 build 176561198000000001x 7656119800000000";
        let out = redact(text, Some(r"c:\users\kim"));
        assert_eq!(
            out,
            "joined <steamid> at %USERPROFILE%\\game.exe\n\
             link <invite link> end\n\
             appid 1245620 build 176561198000000001x 7656119800000000"
        );
        assert_eq!(redact("no profile", None), "no profile");
        assert_eq!(redact("hh 12h", Some("ab")), "hh 12h");
    }

    #[test]
    fn debug_formatted_and_forward_slash_profile_paths_are_masked() {
        let text = r#"Args: ["C:\\Users\\Kim\\Downloads\\rpf.exe"] cfg c:/users/kim/x"#;
        assert_eq!(
            redact(text, Some(r"C:\Users\Kim")),
            r#"Args: ["%USERPROFILE%\\Downloads\\rpf.exe"] cfg %USERPROFILE%/x"#
        );
    }

    #[test]
    fn newer_steam_ids_and_other_link_forms_are_masked() {
        // Account ids past 2,039,734,271 give SteamID64s that no longer start with 7656119.
        let newer = crate::steam::STEAM_ID_BASE + 3_000_000_000;
        let text = format!(
            "PLAYER 1 {newer} Kim\nlink STEAM://run/1/x and HTTPS://S.TEAM/p/AB-CD\n\
             json {{\"link\":\"http://example.com/j\"}} sizes 10000000000000000"
        );
        assert_eq!(
            redact(&text, None),
            "PLAYER 1 <steamid> Kim\nlink <invite link> and <invite link>\n\
             json {\"link\":\"<invite link>\"} sizes 10000000000000000"
        );
    }

    #[test]
    fn the_steam_client_version_comes_from_its_manifest() {
        let manifest = "\"steam_client_win64\"\n{\n\t\"version\"\t\t\"1734567890\"\n\t\"bootstrapperversion\"\t\"1\"\n}";
        assert_eq!(steam_client_version(manifest), Some("1734567890".into()));
        assert_eq!(steam_client_version("\"x\"\n{\n}"), None);
        // The layout Valve's update server sends: platform key, then a block per package that
        // has no "version" of its own.
        let cdn = "\"win64\"\n{\n\t\"version\"\t\t\"1794536281\"\n\t\"ostype\"\t\t\"win10\"\n\t\"bins_win64\"\n\t{\n\t\t\"file\"\t\t\"bins_win64.zip.0\"\n\t\t\"size\"\t\t\"1\"\n\t}\n}";
        assert_eq!(steam_client_version(cdn), Some("1794536281".into()));
    }

    #[test]
    fn the_64_bit_client_manifest_wins_and_the_32_bit_one_is_the_fallback() {
        let dir = std::env::temp_dir().join(format!("rpf-diag-{}", std::process::id()));
        let package = dir.join("package");
        std::fs::create_dir_all(&package).unwrap();
        let manifest = |v: &str| format!("\"steam_client\"\n{{\n\t\"version\"\t\t\"{v}\"\n}}");
        assert_eq!(installed_client_version(&dir), None);
        std::fs::write(package.join("steam_client_win32.manifest"), manifest("100")).unwrap();
        assert_eq!(installed_client_version(&dir), Some("100".into()));
        std::fs::write(package.join("steam_client_win64.manifest"), manifest("200")).unwrap();
        assert_eq!(installed_client_version(&dir), Some("200".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_report_points_at_the_last_scan_and_ends_with_the_log_tail() {
        let facts = Facts {
            windows: "Windows 11 Pro 24H2 (build 26100)".into(),
            steam_path: Some(r"C:\Program Files (x86)\Steam".into()),
            steam_version: Some("1734567890".into()),
            steam_running: true,
            steam_games: 12,
            x86_helper: Some(false),
            stream_log: String::new(),
        };
        let mut log = format!("[1] {SCAN_MARKER} 3:BCreateRemotePlayGroup\n");
        for i in 0..LOG_TAIL_LINES {
            log.push_str(&format!("[{i}] line\n"));
        }
        let out = report(&facts, &Config::default(), &log, None);
        assert!(out.starts_with(&format!(
            "RemotePlayForever: {}\nWindows: Windows 11",
            env!("CARGO_PKG_VERSION")
        )));
        assert!(out.contains("Steam client version: 1734567890\n"));
        assert!(out.contains("Bitrate: Steam default\n"));
        assert!(out.contains(&format!(
            "Last vtable scan: [1] {SCAN_MARKER} 3:BCreateRemotePlayGroup\n"
        )));
        assert!(out.ends_with(&format!("[{}] line\n", LOG_TAIL_LINES - 1)));

        let short = report(
            &facts,
            &Config::default(),
            &format!("{SCAN_MARKER} x\n"),
            None,
        );
        assert!(short.contains("Last vtable scan: in the log below\n"));
        assert!(short.contains("--- launch.log, last 1 lines ---"));
        let empty = report(&facts, &Config::default(), "", None);
        assert!(empty.contains("Last vtable scan: none logged yet\n"));
        assert!(empty.contains("Steam 32-bit overlay helper: missing"));
        assert!(
            !empty.contains("streaming_log.txt"),
            "no Steam log, no section"
        );
    }

    #[test]
    fn addresses_and_steamid3s_in_steams_log_are_masked_but_versions_are_not() {
        assert_eq!(
            mask_network("client 83.21.4.200:27031 [U:1:40000001] joined."),
            "client <ip>:27031 <steamid> joined."
        );
        assert_eq!(mask_network("ends at 10.0.0.1."), "ends at <ip>.");
        assert_eq!(
            mask_network("build 1.2.3.4.5 v2.0 999.1.1.1 [U:1:] [x]"),
            "build 1.2.3.4.5 v2.0 999.1.1.1 [U:1:] [x]"
        );
    }

    #[test]
    fn the_end_of_steams_streaming_log_comes_before_ours_and_is_masked() {
        let mut stream_log = String::from("old line\n");
        for i in 0..STREAM_LOG_TAIL_LINES - 1 {
            stream_log.push_str(&format!("stream {i}\n"));
        }
        stream_log.push_str("Remote client 76561198000000001 at 192.168.1.20 connected\n");
        let facts = Facts {
            windows: "Windows 11".into(),
            steam_path: None,
            steam_version: None,
            steam_running: false,
            steam_games: 0,
            x86_helper: None,
            stream_log,
        };
        let out = report(&facts, &Config::default(), "ours\n", None);
        let section = format!(
            "--- Steam streaming_log.txt, last {STREAM_LOG_TAIL_LINES} lines ---\nstream 0\n"
        );
        assert!(out.contains(&section));
        assert!(!out.contains("old line"));
        assert!(out.contains("Remote client <steamid> at <ip> connected\n\n--- launch.log"));
        assert!(out.ends_with("ours\n"));
        assert!(out.contains("Steam 32-bit overlay helper: unknown\n"));
    }

    /// Unmasked SteamID64s left in `text` (the 7656119... range of individual accounts).
    fn bare_steam_ids(text: &str) -> Vec<&str> {
        text.split(|c: char| !c.is_ascii_digit())
            .filter(|w| w.len() == 17 && w.starts_with("7656119"))
            .collect()
    }

    #[test]
    #[ignore = "reads this machine's Steam install and launch.log; run by hand"]
    fn the_report_from_this_machine_leaks_nothing() {
        let steam = crate::steam::SteamInstallation::detect().expect("Steam installed");
        let report = collect(&Config::default(), Some(&steam.steam_path), 1);
        let real_log = std::env::var("LOCALAPPDATA")
            .map(|d| read_lossy(&Path::new(&d).join("RemotePlayForever").join("launch.log")))
            .unwrap_or_default();
        let profile = std::env::var("USERPROFILE").ok();
        let masked_log = redact(&real_log, profile.as_deref());
        for text in [&report, &masked_log] {
            assert_eq!(bare_steam_ids(text), Vec::<&str>::new());
            assert!(!text.contains("s.team/p/"), "invite link left");
            assert!(
                !text.contains("s.team/remoteplay/connect/"),
                "join link left"
            );
            if let Some(profile) = &profile {
                assert!(!text.to_lowercase().contains(&profile.to_lowercase()));
            }
        }
        assert!(report.contains("Steam client"), "{report}");
        println!("{report}");
    }
}
