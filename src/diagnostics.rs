//! The "Copy diagnostic report" text: versions, Steam state, the settings that change a
//! session, the last vtable scan and the end of `launch.log`, with personal bits masked.

use std::path::Path;

use crate::config::Config;

/// Lines of `launch.log` the report ends with.
const LOG_TAIL_LINES: usize = 120;
/// The log line naming the Remote Play methods the last session host found.
const SCAN_MARKER: &str = "rpt: Remote Play methods in this Steam build:";

/// What the report says about the machine, gathered by [`collect`].
pub struct Facts {
    pub windows: String,
    pub steam_path: Option<String>,
    pub steam_version: Option<String>,
    pub steam_running: bool,
    pub steam_games: usize,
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

/// Gather everything and build the report.
pub fn collect(config: &Config, steam_path: Option<&Path>, steam_games: usize) -> String {
    let steam_version = steam_path.and_then(installed_client_version);
    let facts = Facts {
        windows: windows_version(),
        steam_path: steam_path.map(|p| p.display().to_string()),
        steam_version,
        steam_running: crate::steam::active_user() != 0,
        steam_games,
    };
    let log = std::fs::read(crate::runner::get_log_path())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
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
    }
}
