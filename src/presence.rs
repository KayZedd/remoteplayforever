//! Shows the host as playing the session's game for as long as the session runs.
//!
//! Steam's chat draws a Remote Play invite with a **Connect** button only while the inviter
//! plays the invite's game (`inviter.persona.m_unGamePlayedAppID == invite.appID` in
//! `steamui`); otherwise the friend gets the invite as plain text. A game started through the
//! overlay launcher does not count: Steam tracks its processes for capture but never marks the
//! app as running.
//!
//! A process whose Steam pipe is opened with `SteamAppId` set does count ("AppID 480 state
//! changed : Fully Installed,App Running" in `logs\content_log.txt`). That cannot be the session
//! host itself: on a pipe that belongs to an app, Steam no longer delivers the Remote Play invite
//! result (callback 1100028), so neither links nor friend invites would work. A separate helper
//! (`--app-presence`) holds the app's pipe instead, until its stdin closes.

use anyhow::{Context, Result, ensure};
use libloading::os::windows::Library;
use std::ffi::c_void;
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

type Client = *mut c_void;

/// Environment that makes a process's Steam pipe belong to `appid`.
pub fn presence_env(appid: u32) -> [(&'static str, String); 2] {
    [
        ("SteamAppId", appid.to_string()),
        ("SteamGameId", appid.to_string()),
    ]
}

/// The helper process; dropping it ends the presence.
pub struct Presence {
    child: Child,
}

impl Presence {
    pub fn start(appid: u32) -> Result<Self> {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let child = Command::new(std::env::current_exe()?)
            .arg("--app-presence")
            .envs(presence_env(appid))
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("start the presence helper")?;
        Ok(Self { child })
    }
}

impl Drop for Presence {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        for _ in 0..50 {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `--app-presence`: hold a Steam pipe for the app named in `SteamAppId` until stdin closes
/// (the session host ended or died).
pub fn helper() -> Result<()> {
    use std::io::Read;
    let appid = std::env::var("SteamAppId").unwrap_or_default();
    let pipe = Pipe::open().inspect_err(|e| crate::runner::log(&format!("presence: {e:#}")))?;
    crate::runner::log(&format!("presence: Steam shows app {appid} as running"));
    let _ = std::io::stdin().lock().read_to_end(&mut Vec::new());
    drop(pipe);
    crate::runner::log(&format!("presence: app {appid} closed"));
    Ok(())
}

struct Pipe {
    client: Client,
    pipe: i32,
    user: i32,
    _library: Library,
}

/// `ISteamClient` method index; the order is part of the versioned `SteamClient023` interface.
unsafe fn method<F: Copy>(client: Client, index: usize) -> F {
    let f = unsafe { crate::steam::vfn(client, index) };
    unsafe { std::mem::transmute_copy::<*const c_void, F>(&f) }
}

impl Pipe {
    fn open() -> Result<Self> {
        let steam = crate::steam::SteamInstallation::detect()?;
        let path = steam.steam_path.join("steamclient64.dll").canonicalize()?;
        unsafe {
            let library = Library::load_with_flags(
                &path,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .with_context(|| format!("Load {}", path.display()))?;
            let create = library
                .get::<unsafe extern "C" fn(*const i8, *mut i32) -> Client>(b"CreateInterface\0")?;
            let client = create(c"SteamClient023".as_ptr(), std::ptr::null_mut());
            ensure!(!client.is_null(), "SteamClient023 unavailable");
            let create_pipe: unsafe extern "C" fn(Client) -> i32 = method(client, 0);
            let pipe = create_pipe(client);
            ensure!(pipe != 0, "Could not open a Steam client pipe");
            let connect: unsafe extern "C" fn(Client, i32) -> i32 = method(client, 2);
            let user = connect(client, pipe);
            let pipe = Self {
                client,
                pipe,
                user,
                _library: library,
            };
            ensure!(user != 0, "Nobody is signed in to Steam");
            Ok(pipe)
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        unsafe {
            if self.user != 0 {
                let release_user: unsafe extern "C" fn(Client, i32, i32) = method(self.client, 4);
                release_user(self.client, self.pipe, self.user);
            }
            let release_pipe: unsafe extern "C" fn(Client, i32) -> bool = method(self.client, 1);
            release_pipe(self.client, self.pipe);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_runs_as_the_sessions_game() {
        // Without these Steam does not show the host in game and friend invites arrive as text.
        assert_eq!(
            presence_env(480),
            [("SteamAppId", "480".into()), ("SteamGameId", "480".into())]
        );
    }
}
