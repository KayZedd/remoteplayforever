//! Cover art the user gave Steam: custom grid images, including those of non-Steam shortcuts.

use std::path::{Path, PathBuf};

use crate::config::same_path;

/// The `userdata/<account>` folders to look in: the signed-in user's, or every user's when
/// Steam is not running.
pub fn user_dirs(steam_path: &Path, active_account: u32) -> Vec<PathBuf> {
    let userdata = steam_path.join("userdata");
    if active_account != 0 {
        return vec![userdata.join(active_account.to_string())];
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&userdata)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_dir()
                        && p.file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n != "0" && n.bytes().all(|b| b.is_ascii_digit()))
                })
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    dirs
}

/// The portrait image set under Steam > Manage > Set custom artwork, if any.
pub fn grid_cover(user_dirs: &[PathBuf], appid: u32) -> Option<PathBuf> {
    user_dirs.iter().find_map(|dir| {
        let grid = dir.join("config").join("grid");
        ["png", "jpg", "jpeg"]
            .iter()
            .map(|ext| grid.join(format!("{appid}p.{ext}")))
            .find(|p| p.is_file())
    })
}

/// A non-Steam game added to Steam: its id (used for grid art) and executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub appid: u32,
    pub exe: PathBuf,
}

/// Non-Steam shortcuts of every folder in `user_dirs`.
pub fn shortcuts(user_dirs: &[PathBuf]) -> Vec<Shortcut> {
    user_dirs
        .iter()
        .filter_map(|dir| std::fs::read(dir.join("config").join("shortcuts.vdf")).ok())
        .flat_map(|bytes| parse_shortcuts(&bytes).unwrap_or_default())
        .collect()
}

/// The shortcut id Steam gave the game at `exe`.
pub fn shortcut_appid(shortcuts: &[Shortcut], exe: &Path) -> Option<u32> {
    shortcuts
        .iter()
        .find(|s| same_path(&s.exe, exe))
        .map(|s| s.appid)
}

#[derive(Debug, PartialEq)]
enum Value {
    Map(Vec<(String, Value)>),
    Str(String),
    Int(i32),
    Other,
}

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(items) => items
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Parse Steam's binary `shortcuts.vdf`. `None` when the file is not in that format.
fn parse_shortcuts(bytes: &[u8]) -> Option<Vec<Shortcut>> {
    let mut pos = 0;
    let root = parse_map(bytes, &mut pos, 0)?;
    let Some(Value::Map(entries)) = root.get("shortcuts") else {
        return None;
    };
    Some(
        entries
            .iter()
            .filter_map(|(_, entry)| {
                let Some(Value::Int(appid)) = entry.get("appid") else {
                    return None;
                };
                let Some(Value::Str(exe)) = entry.get("exe") else {
                    return None;
                };
                let exe = exe.trim().trim_matches('"');
                (!exe.is_empty()).then(|| Shortcut {
                    // Steam stores the unsigned id in a signed field.
                    appid: *appid as u32,
                    exe: PathBuf::from(exe),
                })
            })
            .collect(),
    )
}

/// Nesting deeper than this is not a shortcuts file.
const MAX_DEPTH: usize = 16;

fn parse_map(bytes: &[u8], pos: &mut usize, depth: usize) -> Option<Value> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut items = Vec::new();
    loop {
        let kind = *bytes.get(*pos)?;
        *pos += 1;
        if kind == 0x08 {
            return Some(Value::Map(items));
        }
        let key = read_cstr(bytes, pos)?;
        let value = match kind {
            0x00 => parse_map(bytes, pos, depth + 1)?,
            0x01 => Value::Str(read_cstr(bytes, pos)?),
            0x02 => Value::Int(i32::from_le_bytes(take::<4>(bytes, pos)?)),
            // float32, pointer, colour
            0x03 | 0x04 | 0x06 => {
                take::<4>(bytes, pos)?;
                Value::Other
            }
            // uint64, int64
            0x07 | 0x0A => {
                take::<8>(bytes, pos)?;
                Value::Other
            }
            _ => return None,
        };
        items.push((key, value));
    }
}

fn read_cstr(bytes: &[u8], pos: &mut usize) -> Option<String> {
    let rest = bytes.get(*pos..)?;
    let len = rest.iter().position(|b| *b == 0)?;
    *pos += len + 1;
    Some(String::from_utf8_lossy(&rest[..len]).into_owned())
}

fn take<const N: usize>(bytes: &[u8], pos: &mut usize) -> Option<[u8; N]> {
    let out = bytes.get(*pos..*pos + N)?.try_into().ok()?;
    *pos += N;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds binary VDF the way Steam writes it.
    struct Vdf(Vec<u8>);

    impl Vdf {
        fn key(&mut self, kind: u8, key: &str) -> &mut Self {
            self.0.push(kind);
            self.0.extend_from_slice(key.as_bytes());
            self.0.push(0);
            self
        }
        fn map(&mut self, key: &str) -> &mut Self {
            self.key(0x00, key)
        }
        fn str(&mut self, key: &str, value: &str) -> &mut Self {
            self.key(0x01, key);
            self.0.extend_from_slice(value.as_bytes());
            self.0.push(0);
            self
        }
        fn int(&mut self, key: &str, value: i32) -> &mut Self {
            self.key(0x02, key);
            self.0.extend_from_slice(&value.to_le_bytes());
            self
        }
        fn u64(&mut self, key: &str, value: u64) -> &mut Self {
            self.key(0x07, key);
            self.0.extend_from_slice(&value.to_le_bytes());
            self
        }
        fn end(&mut self) -> &mut Self {
            self.0.push(0x08);
            self
        }
    }

    fn sample() -> Vec<u8> {
        let mut v = Vdf(Vec::new());
        v.map("shortcuts")
            .map("0")
            .int("appid", -1_234_567_890)
            .str("AppName", "Old Game")
            .str("Exe", "\"C:\\Games\\Old\\old.exe\"")
            .str("StartDir", "\"C:\\Games\\Old\\\"")
            .int("IsHidden", 0)
            .u64("LastPlayTime", 1_700_000_000)
            .map("tags")
            .str("0", "favorite")
            .end()
            .end();
        v.map("1")
            .int("appid", 42)
            .str("appname", "Emulator")
            .str("exe", "D:\\emu.exe")
            .end();
        v.end().end();
        v.0
    }

    #[test]
    fn reads_the_id_and_executable_of_each_shortcut() {
        let list = parse_shortcuts(&sample()).unwrap();
        assert_eq!(
            list,
            vec![
                Shortcut {
                    appid: (-1_234_567_890i32) as u32,
                    exe: PathBuf::from(r"C:\Games\Old\old.exe"),
                },
                Shortcut {
                    appid: 42,
                    exe: PathBuf::from(r"D:\emu.exe"),
                },
            ]
        );
        assert_eq!(
            shortcut_appid(&list, Path::new(r"c:\games\old\OLD.EXE")),
            Some(3_060_399_406)
        );
        assert_eq!(shortcut_appid(&list, Path::new(r"C:\other.exe")), None);
    }

    #[test]
    fn rejects_files_that_are_not_binary_vdf() {
        let full = sample();
        for cut in [0, 1, 10, full.len() / 2, full.len() - 1] {
            assert_eq!(parse_shortcuts(&full[..cut]), None, "cut at {cut}");
        }
        assert_eq!(parse_shortcuts(b"\"shortcuts\"\n{\n}\n"), None);
        let mut deep = Vec::new();
        for _ in 0..100 {
            deep.extend_from_slice(b"\x00a\x00");
        }
        assert_eq!(parse_shortcuts(&deep), None);
    }

    #[test]
    fn finds_portrait_grid_art_of_the_first_user_that_has_it() {
        let root = std::env::temp_dir().join(format!("rpf-grid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let a = root.join("userdata").join("111");
        let b = root.join("userdata").join("222");
        std::fs::create_dir_all(a.join("config/grid")).unwrap();
        std::fs::create_dir_all(b.join("config/grid")).unwrap();
        std::fs::create_dir_all(root.join("userdata").join("0")).unwrap();
        std::fs::write(b.join("config/grid/70p.jpg"), b"x").unwrap();
        // The wide banner is not a portrait cover.
        std::fs::write(a.join("config/grid/70.png"), b"x").unwrap();

        let all = user_dirs(&root, 0);
        assert_eq!(all, vec![a.clone(), b.clone()]);
        assert_eq!(grid_cover(&all, 70), Some(b.join("config/grid/70p.jpg")));
        assert_eq!(grid_cover(&user_dirs(&root, 111), 70), None);
        assert_eq!(grid_cover(&all, 71), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[ignore = "reads this machine's Steam userdata; run by hand"]
    fn this_machines_shortcuts_and_grid_art_resolve() {
        let steam = crate::steam::SteamInstallation::detect().expect("Steam installed");
        let users = user_dirs(&steam.steam_path, crate::steam::active_user());
        assert!(!users.is_empty(), "no Steam userdata folder");
        let found = shortcuts(&users);
        for s in &found {
            // Steam marks shortcut ids with the top bit.
            assert!(s.appid & 0x8000_0000 != 0, "{s:?}");
            assert!(!s.exe.as_os_str().is_empty(), "{s:?}");
            assert_eq!(shortcut_appid(&found, &s.exe), Some(s.appid));
        }
        let with_art = found
            .iter()
            .filter(|s| grid_cover(&users, s.appid).is_some())
            .count();
        println!(
            "{} user dirs, {} shortcuts, {with_art} with portrait art",
            users.len(),
            found.len()
        );
    }
}
