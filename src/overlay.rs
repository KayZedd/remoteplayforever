//! Starts a non-Steam game with the Steam overlay inside it (runs as its own process:
//! `--overlay-launch <gameid> <exe> [args]`).
//!
//! The overlay is what gives a game Steam Input and Remote Play Together guest controllers, and
//! lets Steam capture the game window instead of the desktop. Steam only puts it into games it
//! launches itself, but the overlay DLL follows child processes on its own: load Steam's
//! `GameOverlayRenderer64.dll` here, tell it which game id we are through the environment, and
//! every process started from here gets the overlay under that id. Nothing in the game's folder
//! is touched and no foreign code is written into the game by us.
//!
//! It is a separate, windowless process so the overlay never hooks the GUI's own renderer.

use crate::runner::log;
use std::path::Path;
use std::process::Command;

/// Chromium switches that let the overlay draw in a Chromium-based program (Electron and the
/// like). Chromium renders in a separate GPU process and presents through DirectComposition, so
/// the overlay in the window's process never sees a frame: Shift+Tab does nothing and Steam
/// never starts `gameoverlayui64.exe` for it. With the GPU in the window's process and plain
/// swap chains, Steam starts the overlay for the window's process (checked on Grimoire, an
/// Electron app). Steamworks bindings for Electron ask for the same two switches.
const CHROMIUM_OVERLAY_SWITCHES: [&str; 2] = ["--in-process-gpu", "--disable-direct-composition"];

/// Is `target` a Chromium-based program? Electron ships `LICENSE.electron.txt` next to the exe;
/// Chromium-based programs ship `chrome_100_percent.pak`.
fn is_chromium_app(target: &Path) -> bool {
    target.parent().is_some_and(|dir| {
        ["LICENSE.electron.txt", "chrome_100_percent.pak"]
            .iter()
            .any(|marker| dir.join(marker).is_file())
    })
}

/// `args` plus the overlay switches a Chromium-based `target` needs, unless already given.
fn with_overlay_switches(target: &Path, args: &[String]) -> Vec<String> {
    let mut all = args.to_vec();
    if is_chromium_app(target) {
        for switch in CHROMIUM_OVERLAY_SWITCHES {
            if !all.iter().any(|a| a == switch) {
                all.push(switch.into());
            }
        }
    }
    all
}

fn game_command(target: &Path, args: &[String]) -> Command {
    let mut command = crate::runner::command_for(target);
    let args = with_overlay_switches(target, args);
    if is_chromium_app(target) {
        log(&format!(
            "overlay: Chromium-based program, starting it with {}",
            CHROMIUM_OVERLAY_SWITCHES.join(" ")
        ));
    }
    command.args(args);
    // SDL filters Steam's emulated controllers unless the game opts in. Steam
    // normally supplies this when it launches a game; loading the overlay here
    // does not. Set it only on the child so SDL games can see local Steam Input
    // controllers and Remote Play Together guests, without changing the GUI's
    // environment or disabling SDL's other device filters.
    command.env("SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD", "1");
    command
}

/// Run `target` under the overlay and wait for it. Returns the process exit code.
pub fn run_launcher(game_id: u32, target: &Path, args: &[String]) -> i32 {
    let id = game_id.to_string();
    // Read by the overlay DLL when it loads, and inherited by the game.
    unsafe {
        std::env::set_var("SteamGameId", &id);
        std::env::set_var("SteamOverlayGameId", &id);
    }

    match load_overlay() {
        Ok(path) => log(&format!("overlay: loaded {path} for game id {id}")),
        Err(e) => log(&format!(
            "overlay: not loaded ({e}); starting the game without it"
        )),
    }

    let mut command = game_command(target, args);
    match command.spawn() {
        Ok(mut child) => {
            log(&format!(
                "overlay: started {:?}, PID {}",
                target,
                child.id()
            ));
            std::thread::spawn(frame_pump);
            child.wait().ok().and_then(|s| s.code()).unwrap_or(0)
        }
        Err(e) => {
            log(&format!("overlay: could not start {:?}: {e}", target));
            1
        }
    }
}

/// How often the windows of the launched program are asked to redraw.
const PUMP_INTERVAL: std::time::Duration = std::time::Duration::from_millis(16);
/// How often the set of processes under the launcher is read again.
const PUMP_PROCESS_REFRESH: std::time::Duration = std::time::Duration::from_secs(1);

/// The overlay draws only when the program presents a frame, and while it is open it takes the
/// mouse and keyboard. A program that draws only when something changes (egui, most desktop
/// apps; seen with ArtCraft) presents a few times a second at most: the open overlay then
/// runs at ~3 FPS and swallows every click, and Steam logs "The game hasn't rendered a frame
/// from us in over 10 seconds". Asking the program's windows to repaint (`WM_PAINT`) about 60
/// times a second gives the overlay its frames. Games that render on their own anyway ignore
/// the extra paint message. `BOverlayNeedsPresent` would say when frames are needed, but it
/// answers only inside the program's own process.
fn frame_pump() {
    let me = std::process::id();
    let mut ours = Vec::new();
    let mut refreshed: Option<std::time::Instant> = None;
    loop {
        if refreshed.is_none_or(|at| at.elapsed() >= PUMP_PROCESS_REFRESH) {
            ours = crate::rpt::descendants(&crate::rpt::process_list(), me);
            refreshed = Some(std::time::Instant::now());
        }
        for hwnd in pump_targets(&top_level_windows(), &ours) {
            repaint(hwnd);
        }
        std::thread::sleep(PUMP_INTERVAL);
    }
}

/// A top-level window: handle, owning process, visible, minimized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TopWindow {
    hwnd: isize,
    pid: u32,
    visible: bool,
    minimized: bool,
}

/// The windows to repaint: visible, not minimized, owned by one of `pids`.
fn pump_targets(windows: &[TopWindow], pids: &[u32]) -> Vec<isize> {
    windows
        .iter()
        .filter(|w| w.visible && !w.minimized && pids.contains(&w.pid))
        .map(|w| w.hwnd)
        .collect()
}

fn top_level_windows() -> Vec<TopWindow> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    };
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
        let found = unsafe { &mut *(data as *mut Vec<TopWindow>) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        found.push(TopWindow {
            hwnd: hwnd as isize,
            pid,
            visible: unsafe { IsWindowVisible(hwnd) } != 0,
            minimized: unsafe { IsIconic(hwnd) } != 0,
        });
        1
    }
    let mut found: Vec<TopWindow> = Vec::new();
    unsafe { EnumWindows(Some(collect), &mut found as *mut _ as LPARAM) };
    found
}

fn repaint(hwnd: isize) {
    use windows_sys::Win32::Graphics::Gdi::{RDW_INVALIDATE, RedrawWindow};
    unsafe {
        RedrawWindow(
            hwnd as _,
            std::ptr::null(),
            std::ptr::null_mut(),
            RDW_INVALIDATE,
        )
    };
}

fn load_overlay() -> Result<String, String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
    };

    let steam = crate::steam::SteamInstallation::detect().map_err(|e| e.to_string())?;
    let dll = steam.steam_path.join("GameOverlayRenderer64.dll");
    if !dll.exists() {
        return Err(format!("missing {}", dll.display()));
    }
    let wide: Vec<u16> = dll
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    if module.is_null() {
        return Err(format!("LoadLibrary failed for {}", dll.display()));
    }
    Ok(dll.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_programs_shown_windows_are_asked_to_repaint() {
        let window = |hwnd, pid, visible, minimized| TopWindow {
            hwnd,
            pid,
            visible,
            minimized,
        };
        let windows = [
            window(1, 10, true, false),  // the program's window
            window(2, 10, false, false), // hidden helper window of the program
            window(3, 10, true, true),   // minimized: nothing to draw
            window(4, 99, true, false),  // someone else's window
            window(5, 11, true, false),  // a child process's window
        ];
        assert_eq!(pump_targets(&windows, &[10, 11]), [1, 5]);
        assert!(pump_targets(&windows, &[]).is_empty());
    }

    #[test]
    fn chromium_programs_get_the_switches_the_overlay_needs() {
        let dir = std::env::temp_dir().join(format!("rpf-overlay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("Grimoire.exe");
        let plain = with_overlay_switches(&exe, &["--level".into(), "2".into()]);
        assert_eq!(plain, ["--level", "2"], "not Chromium: arguments untouched");

        std::fs::write(dir.join("LICENSE.electron.txt"), "").unwrap();
        assert_eq!(
            with_overlay_switches(&exe, &["--level".into(), "2".into()]),
            [
                "--level",
                "2",
                "--in-process-gpu",
                "--disable-direct-composition"
            ]
        );
        // A switch the user already passed is not doubled.
        assert_eq!(
            with_overlay_switches(&exe, &["--in-process-gpu".into()]),
            ["--in-process-gpu", "--disable-direct-composition"]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn launched_child_can_read_the_sdl_steam_virtual_gamepad_opt_in() {
        let key = "SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD";
        let parent_value = std::env::var_os(key);
        let shell = std::env::var_os("COMSPEC").expect("Windows command interpreter");
        let output = game_command(
            Path::new(&shell),
            &["/d".into(), "/c".into(), format!("echo %{key}%")],
        )
        .output()
        .expect("launch child to inspect its environment");

        assert!(output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "1");
        assert_eq!(std::env::var_os(key), parent_value);
    }
}
