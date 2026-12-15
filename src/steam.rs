use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use winreg::RegKey;
use winreg::enums::*;

use crate::i18n::tr;

pub(crate) unsafe fn vfn(obj: *mut std::ffi::c_void, index: usize) -> *const std::ffi::c_void {
    unsafe { *(*(obj as *const *const *const std::ffi::c_void)).add(index) }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SteamApp {
    pub appid: u32,
    pub name: String,
    pub install_dir: PathBuf,
    pub executable: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct SteamInstallation {
    pub steam_path: PathBuf,
    pub libraries: Vec<PathBuf>,
}

impl SteamInstallation {
    /// Detect Steam installation path from Windows Registry or common locations
    pub fn detect() -> Result<Self> {
        let steam_path = Self::find_steam_path()?;
        let libraries = Self::find_libraries(&steam_path);
        Ok(Self {
            steam_path,
            libraries,
        })
    }

    fn find_steam_path() -> Result<PathBuf> {
        // Try reading HKCU\Software\Valve\Steam\SteamPath
        if let Ok(hkcu) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam")
            && let Ok(path_str) = hkcu.get_value::<String, _>("SteamPath")
        {
            let path = PathBuf::from(path_str.replace('/', "\\"));
            if path.exists() {
                return Ok(path);
            }
        }

        // Try reading HKLM\SOFTWARE\WOW6432Node\Valve\Steam\InstallPath
        if let Ok(hklm) =
            RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\WOW6432Node\\Valve\\Steam")
            && let Ok(path_str) = hklm.get_value::<String, _>("InstallPath")
        {
            let path = PathBuf::from(path_str);
            if path.exists() {
                return Ok(path);
            }
        }

        // Common fallback paths
        let fallbacks = [
            PathBuf::from(r"C:\Program Files (x86)\Steam"),
            PathBuf::from(r"C:\Program Files\Steam"),
        ];

        for fb in &fallbacks {
            if fb.exists() {
                return Ok(fb.clone());
            }
        }

        anyhow::bail!(
            "{}",
            tr(
                "Steam installation not found in the registry or the standard folders.",
                "Nie znaleziono instalacji Steam w rejestrze ani standardowych folderach."
            )
        )
    }

    fn find_libraries(steam_path: &Path) -> Vec<PathBuf> {
        let mut libs: Vec<PathBuf> = Vec::new();
        let norm_steam = PathBuf::from(steam_path.to_string_lossy().replace('/', "\\"));
        libs.push(norm_steam);

        let vdf_path = steam_path.join("steamapps").join("libraryfolders.vdf");
        if let Ok(content) = std::fs::read_to_string(&vdf_path) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("\"path\"") {
                    let parts: Vec<&str> = trimmed.split('"').collect();
                    if parts.len() >= 4 {
                        let norm = PathBuf::from(parts[3].replace(r"\\", r"\").replace('/', "\\"));
                        let norm_lower = norm.to_string_lossy().to_lowercase();
                        if norm.exists()
                            && !libs
                                .iter()
                                .any(|p| p.to_string_lossy().to_lowercase() == norm_lower)
                        {
                            libs.push(norm);
                        }
                    }
                }
            }
        }

        libs
    }

    /// Scan all libraries for installed Steam games
    pub fn get_installed_apps(&self) -> Vec<SteamApp> {
        let mut apps = Vec::new();

        for lib in &self.libraries {
            let steamapps_dir = lib.join("steamapps");
            if !steamapps_dir.exists() {
                continue;
            }

            if let Ok(entries) = std::fs::read_dir(&steamapps_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Some(file_name) = path.file_name().and_then(|f| f.to_str())
                        && file_name.starts_with("appmanifest_")
                        && file_name.ends_with(".acf")
                        && let Some(app) = parse_appmanifest(&path, lib)
                        && !apps.iter().any(|a: &SteamApp| a.appid == app.appid)
                    {
                        apps.push(app);
                    }
                }
            }
        }

        apps.sort_by_key(|a| a.name.to_lowercase());
        apps
    }
}

/// Parse a single appmanifest_*.acf file
fn parse_appmanifest(manifest_path: &Path, library_root: &Path) -> Option<SteamApp> {
    let content = std::fs::read_to_string(manifest_path).ok()?;

    let mut appid = None;
    let mut name = None;
    let mut installdir = None;

    for line in content.lines() {
        let trimmed = line.trim();
        let tokens = extract_quoted_tokens(trimmed);
        if tokens.len() >= 2 {
            match tokens[0].to_lowercase().as_str() {
                "appid" => {
                    if let Ok(id) = tokens[1].parse::<u32>() {
                        appid = Some(id);
                    }
                }
                "name" => {
                    name = Some(tokens[1].clone());
                }
                "installdir" => {
                    installdir = Some(tokens[1].clone());
                }
                _ => {}
            }
        }
    }

    let appid = appid?;
    let name = name.unwrap_or_else(|| format!("App {appid}"));
    let installdir = installdir.unwrap_or_default();

    let full_install_dir = library_root
        .join("steamapps")
        .join("common")
        .join(&installdir);
    let executable = find_game_executable(&full_install_dir, &installdir);

    Some(SteamApp {
        appid,
        name,
        install_dir: full_install_dir,
        executable,
    })
}

/// Extract quoted strings from a line (handles escaped quotes basic)
fn extract_quoted_tokens(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quote = false;
    let mut escaped = false;

    for c in line.chars() {
        if escaped {
            current.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            if in_quote {
                tokens.push(current.clone());
                current.clear();
                in_quote = false;
            } else {
                in_quote = true;
            }
        } else if in_quote {
            current.push(c);
        }
    }

    tokens
}

/// Find the main executable in a game's installation directory
pub fn find_game_executable(install_dir: &Path, folder_name: &str) -> Option<PathBuf> {
    if !install_dir.exists() {
        return None;
    }

    let mut candidate_exes = Vec::new();

    // Check directly in root directory
    if let Ok(entries) = std::fs::read_dir(install_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if is_potential_game_exe(&path) {
                candidate_exes.push(path);
            }
        }
    }

    // Check in common subdirectories (bin, bin/x64, x64, etc.)
    let subdirs = ["bin", "bin/x64", "bin/win64", "x64", "Win64", "build"];
    for sub in &subdirs {
        let sub_path = install_dir.join(sub);
        if sub_path.exists()
            && let Ok(entries) = std::fs::read_dir(&sub_path)
        {
            for entry in entries.flatten() {
                let path = entry.path();
                if is_potential_game_exe(&path) {
                    candidate_exes.push(path);
                }
            }
        }
    }

    if candidate_exes.is_empty() {
        return None;
    }

    // Score candidates: prefer exe matching folder_name or game name
    let lower_folder = folder_name.to_lowercase().replace(' ', "");
    for exe in &candidate_exes {
        if let Some(stem) = exe.file_stem().and_then(|s| s.to_str()) {
            let lower_stem = stem.to_lowercase().replace(' ', "");
            if lower_stem == lower_folder
                || lower_stem.contains(&lower_folder)
                || lower_folder.contains(&lower_stem)
            {
                return Some(exe.clone());
            }
        }
    }

    // Default to the first candidate (or biggest by file size)
    candidate_exes.sort_by(|a, b| {
        let size_a = std::fs::metadata(a).map(|m| m.len()).unwrap_or(0);
        let size_b = std::fs::metadata(b).map(|m| m.len()).unwrap_or(0);
        size_b.cmp(&size_a)
    });

    candidate_exes.into_iter().next()
}

fn is_potential_game_exe(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if !ext.eq_ignore_ascii_case("exe") {
        return false;
    }

    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    // Ignore helper / updater / crash tools
    let ignored = [
        "crash",
        "report",
        "unins",
        "setup",
        "helper",
        "update",
        "redist",
        "vcredist",
        "dxsetup",
        "dotnet",
        "eac",
        "anticheat",
        "launcher_prereq",
        "install",
        "cleanup",
        "cef",
        "crashpad",
        "unitycrashhandler",
    ];

    for ign in &ignored {
        if name.contains(ign) {
            return false;
        }
    }

    true
}

fn steam_registry_dword(subkey: &str, value: &str) -> u32 {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(subkey)
        .and_then(|k| k.get_value::<u32, _>(value))
        .unwrap_or(0)
}

/// AppID of the game the Steam client currently tracks as running (0 if none).
pub fn running_appid() -> u32 {
    steam_registry_dword(r"Software\Valve\Steam", "RunningAppID")
}

/// Account id of the user signed in to the running Steam client (0 if Steam is not running / signed out).
pub fn active_user() -> u32 {
    steam_registry_dword(r"Software\Valve\Steam\ActiveProcess", "ActiveUser")
}

/// Snapshot Steam's saved host override before temporarily changing it through IPC.
/// Steam may not have flushed a recent in-memory change to localconfig.vdf yet.
pub fn saved_bitrate_override() -> Result<i32> {
    let account = active_user();
    anyhow::ensure!(
        account != 0,
        "Cannot snapshot bitrate: no signed-in Steam user"
    );
    let path = SteamInstallation::detect()?
        .steam_path
        .join("userdata")
        .join(account.to_string())
        .join("config/localconfig.vdf");
    let bytes = std::fs::read(&path)
        .with_context(|| format!("Cannot snapshot Steam bitrate from {}", path.display()))?;
    parse_bitrate_override(&String::from_utf8_lossy(&bytes))
}

fn parse_bitrate_override(content: &str) -> Result<i32> {
    let mut stack = Vec::new();
    let mut pending = None;
    let mut found = None;
    let mut root_seen = false;
    for line in content.lines() {
        match line.trim() {
            "{" => {
                let key = pending
                    .take()
                    .context("Invalid Steam configuration block")?;
                if stack.is_empty() && key == "UserLocalConfigStore" {
                    root_seen = true;
                }
                stack.push(key);
            }
            "}" => {
                anyhow::ensure!(stack.pop().is_some(), "Unbalanced Steam configuration");
            }
            _ => {
                let tokens = extract_quoted_tokens(line);
                if tokens.len() == 1 {
                    pending = Some(tokens[0].clone());
                }
                if tokens.len() == 2
                    && stack == ["UserLocalConfigStore", "streaming_v2"]
                    && tokens[0] == "BitrateOverride"
                {
                    anyhow::ensure!(found.is_none(), "Duplicate Steam bitrate override");
                    found = Some(
                        tokens[1]
                            .parse::<i32>()
                            .context("Invalid Steam bitrate override")?,
                    );
                }
            }
        }
    }
    anyhow::ensure!(
        root_seen && stack.is_empty(),
        "Incomplete Steam configuration"
    );
    Ok(found.unwrap_or(-1))
}

/// Launch a Steam application under its own AppID via steam.exe or the URL protocol
pub fn launch_steam_app(appid: u32, args: &[String]) -> Result<()> {
    let url = format!("steam://rungameid/{appid}");

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        // 1. Try invoking steam.exe -applaunch directly if steam path is known
        if let Ok(steam) = SteamInstallation::detect() {
            let steam_exe = steam.steam_path.join("steam.exe");
            if steam_exe.exists()
                && let Ok(_) = std::process::Command::new(&steam_exe)
                    .args(["-applaunch", &appid.to_string()])
                    .args(args)
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn()
            {
                return Ok(());
            }
        }

        // 2. Fallback to the URL protocol (cannot carry arguments)
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", &url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .with_context(|| {
                format!(
                    "{} {appid}",
                    tr(
                        "Could not open the Steam URL for AppID",
                        "Nie udało się uruchomić protokołu Steam dla AppID"
                    )
                )
            })?;
    }

    #[cfg(not(windows))]
    {
        let _ = args;
        std::process::Command::new("xdg-open")
            .arg(&url)
            .spawn()
            .with_context(|| {
                format!(
                    "{} {appid}",
                    tr(
                        "Could not open the Steam URL for AppID",
                        "Nie udało się uruchomić protokołu Steam dla AppID"
                    )
                )
            })?;
    }

    Ok(())
}

/// Detect if a target executable belongs to an installed Steam game and return its genuine AppID.
pub fn detect_target_steam_appid(target_path: &Path) -> Option<u32> {
    let target_dir = target_path.parent().unwrap_or_else(|| Path::new("."));

    // 1. Walk up directory tree to find steamapps/appmanifest_*.acf
    let mut current = target_dir;
    while let Some(parent) = current.parent() {
        if let Some(name) = parent.file_name().and_then(|s| s.to_str())
            && name.eq_ignore_ascii_case("common")
            && let Some(steamapps) = parent.parent()
            && let Some(sa_name) = steamapps.file_name().and_then(|s| s.to_str())
            && sa_name.eq_ignore_ascii_case("steamapps")
        {
            let folder_name = current.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if let Ok(entries) = std::fs::read_dir(steamapps) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Some(fname) = path.file_name().and_then(|s| s.to_str())
                        && fname.starts_with("appmanifest_")
                        && fname.ends_with(".acf")
                        && let Ok(content) = std::fs::read_to_string(&path)
                    {
                        let low_content = content.to_lowercase();
                        let target_needle = format!("\"{}\"", folder_name.to_lowercase());
                        if low_content.contains(&target_needle)
                            && let Some(id_str) = fname
                                .strip_prefix("appmanifest_")
                                .and_then(|s| s.strip_suffix(".acf"))
                            && let Ok(id) = id_str.parse::<u32>()
                        {
                            return Some(id);
                        }
                    }
                }
            }
        }
        current = parent;
    }

    // 2. Fallback: match against all detected Steam libraries
    if let Ok(steam_inst) = SteamInstallation::detect() {
        let apps = steam_inst.get_installed_apps();
        let target_norm = target_path
            .to_string_lossy()
            .to_lowercase()
            .replace('/', "\\");
        for app in apps {
            let install_norm = app
                .install_dir
                .to_string_lossy()
                .to_lowercase()
                .replace('/', "\\");
            if target_norm.starts_with(&install_norm) {
                return Some(app.appid);
            }
        }
    }

    None
}

/// SteamID64 of the individual account with 32-bit id `account` is this plus the id.
pub const STEAM_ID_BASE: u64 = 76_561_197_960_265_728;

/// A Steam friend the signed-in user can invite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Friend {
    pub steam: u64,
    pub name: String,
    /// Steam's cached avatar picture, when it has one.
    pub avatar: Option<PathBuf>,
    /// From the Steam client during a session; `None` for the list read from disk.
    pub presence: Option<crate::session::Presence>,
}

/// Steam's cached avatar for `steam` (a SteamID64), if there is one.
fn avatar_path(steam_path: &Path, steam: u64) -> Option<PathBuf> {
    let avatar = steam_path
        .join("config")
        .join("avatarcache")
        .join(format!("{steam}.png"));
    avatar.is_file().then_some(avatar)
}

/// The friend list the session host read from the Steam client, with cached avatars.
pub fn friends_from_host(
    list: Vec<crate::session::FriendState>,
    steam_path: Option<&Path>,
) -> Vec<Friend> {
    list.into_iter()
        .map(|f| Friend {
            avatar: steam_path.and_then(|p| avatar_path(p, f.steam)),
            steam: f.steam,
            name: f.name,
            presence: Some(f.presence),
        })
        .collect()
}

/// The signed-in user's Steam friends, by name, as the client last saved them in localconfig.vdf.
/// Empty when Steam or the signed-in user is not found.
pub fn friends() -> Vec<Friend> {
    let account = active_user();
    let Ok(steam) = SteamInstallation::detect() else {
        return Vec::new();
    };
    if account == 0 {
        return Vec::new();
    }
    let path = steam
        .steam_path
        .join("userdata")
        .join(account.to_string())
        .join("config/localconfig.vdf");
    let Ok(bytes) = std::fs::read(&path) else {
        return Vec::new();
    };
    parse_friends(&String::from_utf8_lossy(&bytes), account)
        .into_iter()
        .map(|(id, name)| {
            let id64 = STEAM_ID_BASE + u64::from(id);
            Friend {
                steam: id64,
                name,
                avatar: avatar_path(&steam.steam_path, id64),
                presence: None,
            }
        })
        .collect()
}

/// (account id, name) of every account under `UserLocalConfigStore/friends`, except `own`,
/// sorted by name. The block also holds settings; only numeric keys with a name are accounts.
fn parse_friends(content: &str, own: u32) -> Vec<(u32, String)> {
    let mut stack: Vec<String> = Vec::new();
    let mut pending = None;
    let mut found: Vec<(u32, String)> = Vec::new();
    for line in content.lines() {
        match line.trim() {
            "{" => stack.push(pending.take().unwrap_or_default()),
            "}" => {
                stack.pop();
            }
            _ => {
                let tokens = extract_quoted_tokens(line);
                if tokens.len() == 1 {
                    pending = Some(tokens[0].clone());
                }
                if tokens.len() == 2
                    && tokens[0] == "name"
                    && !tokens[1].trim().is_empty()
                    && stack.len() == 3
                    && stack[0] == "UserLocalConfigStore"
                    && stack[1] == "friends"
                    && let Ok(id) = stack[2].parse::<u32>()
                    && id != own
                    && !found.iter().any(|(f, _)| *f == id)
                {
                    found.push((id, tokens[1].clone()));
                }
            }
        }
    }
    found.sort_by_key(|(_, name)| name.to_lowercase());
    found
}

/// Minutes played per Steam app, merged over the given `userdata/<account>` folders.
pub fn playtimes(user_dirs: &[PathBuf]) -> std::collections::HashMap<u32, u64> {
    let mut all = std::collections::HashMap::new();
    for dir in user_dirs {
        let Ok(bytes) = std::fs::read(dir.join("config").join("localconfig.vdf")) else {
            continue;
        };
        for (appid, minutes) in parse_playtimes(&String::from_utf8_lossy(&bytes)) {
            let best = all.entry(appid).or_insert(0);
            *best = minutes.max(*best);
        }
    }
    all
}

/// `Playtime` (minutes) of each app under `UserLocalConfigStore/Software/Valve/Steam/apps`.
fn parse_playtimes(content: &str) -> Vec<(u32, u64)> {
    const PATH: [&str; 5] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];
    let mut stack: Vec<String> = Vec::new();
    let mut pending = None;
    let mut found = Vec::new();
    for line in content.lines() {
        match line.trim() {
            "{" => stack.push(pending.take().unwrap_or_default()),
            "}" => {
                stack.pop();
            }
            _ => {
                let tokens = extract_quoted_tokens(line);
                if tokens.len() == 1 {
                    pending = Some(tokens[0].clone());
                }
                if tokens.len() == 2
                    && tokens[0].eq_ignore_ascii_case("Playtime")
                    && stack.len() == PATH.len() + 1
                    && stack
                        .iter()
                        .zip(PATH)
                        .all(|(a, b)| a.eq_ignore_ascii_case(b))
                    && let Ok(appid) = stack[PATH.len()].parse::<u32>()
                    && let Ok(minutes) = tokens[1].parse::<u64>()
                {
                    found.push((appid, minutes));
                }
            }
        }
    }
    found
}

/// Portrait cover art (600x900) the Steam client cached for `appid`, if any. Older clients keep
/// it as `librarycache/<appid>_library_600x900.jpg`, newer ones in a per-game folder that may
/// have one more subfolder.
pub fn library_cover(steam_path: &Path, appid: u32) -> Option<PathBuf> {
    const FILE: &str = "library_600x900.jpg";
    let cache = steam_path.join("appcache").join("librarycache");
    let flat = cache.join(format!("{appid}_{FILE}"));
    if flat.is_file() {
        return Some(flat);
    }
    let dir = cache.join(appid.to_string());
    let direct = dir.join(FILE);
    if direct.is_file() {
        return Some(direct);
    }
    let mut nested: Vec<PathBuf> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .map(|e| e.path().join(FILE))
        .filter(|p| p.is_file())
        .collect();
    nested.sort();
    nested.into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_steam_playtime_only_from_the_apps_block() {
        let text = r#"
"UserLocalConfigStore"
{
	"Software"
	{
		"Valve"
		{
			"Steam"
			{
				"Apps"
				{
					"10"
					{
						"LastPlayed"		"1700000000"
						"Playtime"		"125"
					}
					"20"
					{
						"Playtime2wks"		"5"
					}
					"30"
					{
						"Playtime"		"x"
					}
				}
				"other"
				{
					"40"
					{
						"Playtime"		"999"
					}
				}
			}
		}
	}
}"#;
        assert_eq!(parse_playtimes(text), vec![(10, 125)]);
    }

    #[test]
    fn bitrate_snapshot_uses_only_the_host_setting() {
        let text = "\"UserLocalConfigStore\"\n{\n\"other\"\n{\n\"BitrateOverride\" \"999\"\n}\n\"streaming_v2\"\n{\n\"BitrateOverride\" \"75000\"\n}\n}";
        assert_eq!(parse_bitrate_override(text).unwrap(), 75000);
        assert_eq!(
            parse_bitrate_override("\"UserLocalConfigStore\"\n{\n}").unwrap(),
            -1
        );
        assert!(parse_bitrate_override("").is_err());
        assert!(parse_bitrate_override(&text[..text.len() - 1]).is_err());
        assert!(parse_bitrate_override(&text.replace("75000", "bad")).is_err());
        assert_eq!(
            parse_bitrate_override(&text.replace("75000", "0")).unwrap(),
            0
        );
    }

    #[test]
    fn test_extract_quoted_tokens() {
        let line = r#"    "appid"    "312530"    "#;
        let tokens = extract_quoted_tokens(line);
        assert_eq!(tokens, vec!["appid", "312530"]);

        let line_escaped = r#"    "path"    "C:\\Program Files (x86)\\Steam"    "#;
        let tokens_escaped = extract_quoted_tokens(line_escaped);
        assert_eq!(
            tokens_escaped,
            vec!["path", "C:\\Program Files (x86)\\Steam"]
        );
    }

    #[test]
    fn test_detect_and_installed_apps() {
        if let Ok(steam) = SteamInstallation::detect() {
            let apps = steam.get_installed_apps();
            println!("Found {} apps", apps.len());
        }
    }

    #[test]
    fn test_detect_target_steam_appid_duck_game() {
        let p = Path::new(r"C:\Program Files (x86)\Steam\steamapps\common\Duck Game\DuckGame.exe");
        if p.exists() {
            let id = detect_target_steam_appid(p);
            assert_eq!(id, Some(312530));
        }
    }

    #[test]
    fn friends_are_the_named_accounts_in_the_friends_block() {
        let text = "\"UserLocalConfigStore\"\n{\n\t\"friends\"\n\t{\n\t\t\"PersonaName\"\t\t\"me\"\n\t\t\"111\"\n\t\t{\n\t\t\t\"name\"\t\t\"zosia\"\n\t\t\t\"NameHistory\"\n\t\t\t{\n\t\t\t\t\"0\"\t\t\"old\"\n\t\t\t}\n\t\t}\n\t\t\"222\"\n\t\t{\n\t\t\t\"name\"\t\t\"Bartek\"\n\t\t}\n\t\t\"333\"\n\t\t{\n\t\t\t\"avatar\"\t\t\"x\"\n\t\t}\n\t\t\"999\"\n\t\t{\n\t\t\t\"name\"\t\t\"me\"\n\t\t}\n\t\t\"FriendStoreLocalPrefs_1\"\n\t\t{\n\t\t\t\"name\"\t\t\"not a friend\"\n\t\t}\n\t}\n\t\"other\"\n\t{\n\t\t\"444\"\n\t\t{\n\t\t\t\"name\"\t\t\"elsewhere\"\n\t\t}\n\t}\n}\n";
        assert_eq!(
            parse_friends(text, 999),
            [(222, "Bartek".to_string()), (111, "zosia".to_string())]
        );
        assert!(parse_friends("", 0).is_empty());
    }

    #[test]
    fn library_cover_finds_every_cache_layout() {
        let root = std::env::temp_dir().join(format!("rpf-covers-{}", std::process::id()));
        let cache = root.join("appcache").join("librarycache");
        let write = |p: &Path| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"jpg").unwrap();
        };
        write(&cache.join("10_library_600x900.jpg"));
        write(&cache.join("20").join("library_600x900.jpg"));
        write(&cache.join("30").join("abc123").join("library_600x900.jpg"));
        std::fs::create_dir_all(cache.join("40")).unwrap();

        assert_eq!(
            library_cover(&root, 10),
            Some(cache.join("10_library_600x900.jpg"))
        );
        assert_eq!(
            library_cover(&root, 20),
            Some(cache.join("20").join("library_600x900.jpg"))
        );
        assert_eq!(
            library_cover(&root, 30),
            Some(cache.join("30").join("abc123").join("library_600x900.jpg"))
        );
        assert_eq!(library_cover(&root, 40), None);
        assert_eq!(library_cover(&root, 50), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
