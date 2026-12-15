#![windows_subsystem = "windows"]

mod compat;
mod config;
mod diagnostics;
mod exe_icon;
mod gui;
mod i18n;
mod installer;
mod motion;
mod overlay;
mod presence;
mod rpt;
mod runner;
mod session;
mod steam;
mod steam_art;
mod steam_friends;
mod tray;
mod ui;
mod update;

use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug, Default, Clone)]
#[command(
    name = "remoteplayforever",
    about = "Steam Remote Play Together for any game, Steam or not",
    version
)]
struct Cli {
    /// Game executable to launch with a Remote Play Together session
    #[arg(short, long)]
    run: Option<PathBuf>,

    /// Command-line arguments passed to the game
    #[arg(short, long, num_args = 1..)]
    args: Vec<String>,

    /// Use the console interface instead of the window
    #[arg(long)]
    cli: bool,

    /// List installed Steam games and exit
    #[arg(long)]
    list_games: bool,

    /// Experimental: share only a non-Steam game's window instead of the whole desktop
    #[arg(long)]
    window_stream: bool,

    /// Open the window with made-up games and play-back sessions; nothing is saved or started
    #[arg(long)]
    demo: bool,

    #[arg(long, hide = true)]
    motion_worker: Option<String>,

    /// Internal: hold a Steam pipe for the app in `SteamAppId` until stdin closes
    #[arg(long, hide = true)]
    app_presence: bool,

    /// Internal: session host process for the given AppID
    #[arg(long, hide = true, value_name = "APPID")]
    host_session: Option<u32>,

    /// Internal: start a non-Steam game with the Steam overlay under the given game id
    #[arg(long, hide = true, value_name = "GAMEID")]
    overlay_launch: Option<u32>,

    /// Internal (session host): stream the desktop instead of the game window
    #[arg(long, hide = true)]
    desktop_stream: bool,

    /// Internal (session host): PID of the overlay launcher the game runs under
    #[arg(long, hide = true, value_name = "PID")]
    launcher_pid: Option<u32>,

    /// Internal (session host): host bitrate per guest in Mbps, 0 for Steam's setting
    #[arg(long, hide = true, value_name = "MBPS")]
    bitrate: Option<u32>,

    /// Internal (session host): guests start without the keyboard
    #[arg(long, hide = true)]
    no_keyboard: bool,

    /// Internal (session host): guests start without the mouse
    #[arg(long, hide = true)]
    no_mouse: bool,

    /// Internal (session host): guests start without a controller
    #[arg(long, hide = true)]
    no_controller: bool,

    /// A dropped game file, or extra arguments for the game
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub extra_args: Vec<String>,
}

fn main() -> Result<()> {
    #[cfg(windows)]
    unsafe {
        // If launched from an existing console (PowerShell / cmd), attach to it so stdout works.
        // If launched from Explorer or Steam, this fails silently and creates NO window.
        windows_sys::Win32::System::Console::AttachConsole(u32::MAX);
        // UTF-8 console output (non-ASCII text, box drawing)
        windows_sys::Win32::System::Console::SetConsoleOutputCP(65001);
    }

    std::panic::set_hook(Box::new(|info| {
        let msg = format!("PANIC: {}", info);
        runner::log(&msg);
    }));

    let mut cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e)
            if matches!(
                e.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) =>
        {
            let _ = e.print();
            return Ok(());
        }
        Err(e) => {
            runner::log(&format!("Cli parse fallback: {}", e));
            Cli::default()
        }
    };

    if cli.app_presence {
        return presence::helper();
    }
    if let Some(address) = cli.motion_worker {
        return motion::worker(&address);
    }

    let mut config = config::Config::load();
    // For this run only: the flag is not written to the config.
    runner::force_window_stream(cli.window_stream);
    i18n::set_language(config.language);

    // Helper processes are children of this same executable; they must not run the app startup below.
    if let Some(game_id) = cli.overlay_launch {
        let Some((target, args)) = cli.extra_args.split_first() else {
            std::process::exit(2)
        };
        std::process::exit(overlay::run_launcher(
            game_id,
            std::path::Path::new(target),
            args,
        ));
    }
    if let Some(appid) = cli.host_session {
        let inputs = session::GuestInputs {
            keyboard: !cli.no_keyboard,
            mouse: !cli.no_mouse,
            controller: !cli.no_controller,
        };
        std::process::exit(rpt::run_host(
            appid,
            cli.desktop_stream,
            cli.launcher_pid,
            inputs,
            cli.bitrate.unwrap_or(config.stream_bitrate_mbps),
            &config,
        ));
    }

    runner::log("--- RemotePlayForever started ---");
    runner::log(&format!("Args: {:?}", std::env::args().collect::<Vec<_>>()));

    // If cli.run is a partial path because of unquoted spaces in CLI arguments:
    if let Some(ref r) = cli.run
        && !r.exists()
        && !cli.extra_args.is_empty()
    {
        let mut combined = r.to_string_lossy().to_string();
        let mut matched_index = None;
        for (idx, arg) in cli.extra_args.iter().enumerate() {
            combined.push(' ');
            combined.push_str(arg);
            let test_p = PathBuf::from(&combined);
            if test_p.exists() {
                cli.run = Some(test_p);
                matched_index = Some(idx);
                break;
            }
        }
        if let Some(idx) = matched_index {
            cli.extra_args.drain(0..=idx);
        }
    }

    // Support drag & drop or a direct executable argument:
    if cli.run.is_none()
        && let Some(first) = cli.extra_args.first().cloned()
    {
        let path = PathBuf::from(&first);
        if path.exists()
            && (first.to_lowercase().ends_with(".exe")
                || first.to_lowercase().ends_with(".bat")
                || first.to_lowercase().ends_with(".cmd"))
        {
            cli.run = Some(path);
            cli.extra_args.remove(0);
            if cli.args.is_empty() {
                cli.args = cli.extra_args.clone();
            }
        }
    }

    if let Err(e) = run_app(cli, &mut config) {
        runner::log(&format!("FATAL ERROR in run_app: {:?}", e));
        eprintln!(
            "\n{}: {:?}",
            i18n::tr(
                "RemotePlayForever failed",
                "Wystąpił błąd w RemotePlayForever"
            ),
            e
        );
        eprintln!(
            "{}: {}",
            i18n::tr("Log", "Log"),
            runner::get_log_path().display()
        );
        return Err(e);
    }
    runner::log("run_app finished cleanly");

    Ok(())
}

fn run_app(cli: Cli, config: &mut config::Config) -> Result<()> {
    let steam_inst = steam::SteamInstallation::detect().ok();

    if cli.list_games {
        if let Some(ref steam) = steam_inst {
            let apps = steam.get_installed_apps();
            println!(
                "{} ({}):",
                i18n::tr("Installed Steam games", "Zainstalowane gry Steam"),
                apps.len()
            );
            for app in apps {
                println!(
                    "- {} (AppID: {}) [{}]",
                    app.name,
                    app.appid,
                    app.install_dir.display()
                );
            }
        } else {
            eprintln!(
                "{}",
                i18n::tr(
                    "Steam installation not found.",
                    "Nie wykryto instalacji Steam."
                )
            );
        }
        return Ok(());
    }

    if cli.cli {
        if let Some(ref target) = cli.run {
            config.add_recent(target, &cli.args);
            let _ = config.save();
            return ui::UI::launch_and_wait(config, target, &cli.args);
        }
        return ui::UI::main_menu(config.clone(), steam_inst);
    }

    let autostart = cli.run.map(|target| (target, cli.args));
    gui::run(autostart, cli.demo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_session_host_reads_back_what_the_window_passes() {
        let inputs = session::GuestInputs {
            keyboard: true,
            mouse: false,
            controller: false,
        };
        let args = session::host_args(480, true, None, inputs, 45);
        let cli = Cli::try_parse_from(std::iter::once("remoteplayforever".to_string()).chain(args))
            .unwrap();
        assert_eq!(cli.host_session, Some(480));
        assert_eq!(cli.bitrate, Some(45));
        assert!(cli.desktop_stream && !cli.no_keyboard && cli.no_mouse && cli.no_controller);
        assert_eq!(cli.launcher_pid, None);

        let args = session::host_args(480, false, Some(4242), inputs, 0);
        let cli = Cli::try_parse_from(std::iter::once("remoteplayforever".to_string()).chain(args))
            .unwrap();
        assert_eq!(cli.bitrate, Some(0));
        assert!(!cli.desktop_stream);
        assert_eq!(cli.launcher_pid, Some(4242));
    }
}
