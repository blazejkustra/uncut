//! `uncut-server`: the service on its own, for a computer without a window.

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use std::{env, process, thread};
use uncut_core::release::{Channel, VERSION};

use clap::Parser;
use serde_json::json;
use tokio::signal::unix::{Signal, SignalKind, signal};
use uncut_scene::Fonts;

use crate::http::is_loopback;
use crate::outside::alone;
use crate::pairing::{Pairing, TOKEN_FILE, load_or_make_token};
use crate::{
    Access, Listening, Options, Service, Telemetry, modules, run_as_export_worker,
    run_as_mcp_bridge, run_as_plugin_check, server_log,
};

const SHORTEST_TOKEN: usize = 24;
const TIME_TO_STOP: Duration = Duration::from_secs(1);

const GUIDE: &str = "\
Install on Linux, from the archive uncut-server-linux-arm64.tar.gz or uncut-server-linux-amd64.tar.gz:
  sudo apt install ffmpeg libfontconfig1 libvulkan1 mesa-vulkan-drivers \\
    fonts-noto-core fonts-noto-cjk fonts-noto-color-emoji
  tar -xzf uncut-server-linux-arm64.tar.gz
  uncut-server-linux-arm64/uncut-server

  It runs until its terminal closes.

Or with Docker, from Uncut's source code. It starts again with the computer:
  docker build -f native-app/packaging/linux/Dockerfile -t uncut-server .
  docker run -d --init --restart unless-stopped --name uncut-server \\
    -p 127.0.0.1:8790:8790 -v uncut-server:/data \\
    -e UNCUT_PUBLIC_URL=http://127.0.0.1:8790 uncut-server
  docker logs uncut-server

Connect from your Mac:
  ssh -N -L 8790:127.0.0.1:8790 you@the-server
  The server prints a line that begins with uncut://pair. In Uncut turn on Environments in Settings,
  Labs, then add a machine in Settings, Environments and paste the line. The connection is plain
  http: use SSH as above, Tailscale, or an https proxy whose address is in UNCUT_PUBLIC_URL.
  With --host 0.0.0.0 every computer on the network reaches the server.

Where things are:
  Port 8790. Settings, speech models and the pairing token (server-token) are in ~/.uncut-server, and
  in Docker everything is in the volume at /data. Projects are in the folders you choose in Uncut.
  For another token delete server-token and start again, or set UNCUT_TOKEN.

The agent is the Claude Code or Codex of this computer. Install one here and sign in; in Docker:
  docker exec -it uncut-server bash -c 'curl -fsSL https://claude.ai/install.sh | bash'
  docker exec -it uncut-server claude

Emoji in titles and stickers need an emoji font (fonts-noto-color-emoji), and thumbnails of HDR
footage have their right colours with ffmpeg 8 or later.

uncut-server mcp gives Uncut's tools to a Claude Code or Codex of this computer; uncut-server mcp
--help says how.

uncut-server check-plugin FOLDER says what is wrong with a plugin.";

/// Serves Uncut projects to an Uncut on another computer.
#[derive(Debug, Parser)]
#[command(
    name = "uncut-server",
    version,
    args_override_self = true,
    after_help = GUIDE
)]
struct Arguments {
    /// The address to listen on; 0.0.0.0 lets other computers in
    #[arg(long, default_value = "127.0.0.1")]
    host: String,
    /// The port to listen on; 0 takes a free one
    #[arg(
        long,
        env = "UNCUT_PORT",
        default_value = "0",
        hide_default_value = true
    )]
    port: u16,
    /// Where the settings, the recent projects and the pairing token are kept
    #[arg(long, env = "UNCUT_DATA_DIR")]
    data_dir: Option<PathBuf>,
    /// The file with the pairing token, made when it isn't there
    #[arg(long)]
    token_file: Option<PathBuf>,
}

pub fn run() -> ExitCode {
    run_with(|options| options)
}

/// The app is its own server when its first argument is `server`. This is how one is started over
/// SSH. With `mcp` it works for an agent without a window. None: the app was asked for something
/// else.
pub fn run_in_app(change: impl FnOnce(Options) -> Options) -> Option<ExitCode> {
    let mut arguments: Vec<_> = env::args_os().collect();
    let first = arguments.get(1)?;
    if first == alone::ARGUMENT {
        return Some(alone::run(change));
    }
    if first != "server" {
        return None;
    }
    arguments.remove(1);
    Some(run_as_asked(arguments, change))
}

/// The same with other options than an installed server has, for programs that check it.
pub fn run_with(change: impl FnOnce(Options) -> Options) -> ExitCode {
    if let Some(code) = run_as_export_worker()
        .or_else(run_as_mcp_bridge)
        .or_else(run_as_plugin_check)
    {
        return code;
    }
    if env::args_os()
        .nth(1)
        .is_some_and(|first| first == alone::ARGUMENT)
    {
        return alone::run(change);
    }
    run_as_asked(env::args_os().collect(), change)
}

fn run_as_asked(arguments: Vec<OsString>, change: impl FnOnce(Options) -> Options) -> ExitCode {
    let given_token = take_token();
    let arguments = Arguments::parse_from(arguments);
    match serve(&arguments, given_token, change) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("[uncut] {error}");
            ExitCode::FAILURE
        }
    }
}

/// Takes the token out of the environment, so that no program this one starts can read it.
fn take_token() -> Option<String> {
    let token = env::var("UNCUT_TOKEN").ok();
    // SAFETY: this is the first thing the program does, before it has another thread.
    unsafe { env::remove_var("UNCUT_TOKEN") };
    token.filter(|token| !token.is_empty())
}

fn serve(
    arguments: &Arguments,
    given_token: Option<String>,
    change: impl FnOnce(Options) -> Options,
) -> Result<(), String> {
    let data_folder = data_folder_or_default(arguments.data_dir.clone())?;
    server_log::start(&data_folder);
    let (token, token_file) = match given_token {
        Some(token) => (token, None),
        None => {
            let file = arguments.token_file.clone();
            let file = file.unwrap_or_else(|| data_folder.join(TOKEN_FILE));
            let token = load_or_make_token(&file)
                .map_err(|error| format!("can't keep a pairing token: {error}"))?;
            (token, Some(file))
        }
    };
    refuse_weak_token(&arguments.host, &token)?;
    let telemetry = Telemetry::start(&data_folder, true);
    telemetry.watch_for_crashes();
    let service = start_service(&data_folder, telemetry.clone(), change)?;
    let stops = Stops::listen(&service).map_err(|error| error.to_string())?;
    let access = Access {
        host: arguments.host.clone(),
        port: arguments.port,
        token,
        allowed_origins: allowed_origins(),
    };
    let listening = service
        .listen(access.clone())
        .map_err(|error| format!("can't listen on {}: {error}", arguments.host))?;
    tracing::info!(
        "started, version {}, port {}",
        VERSION,
        listening.address().port()
    );
    if !Fonts::load(&[]).has_emoji() {
        tracing::warn!(
            "no emoji font is installed: emoji in titles and stickers come out as empty boxes or \
             without their colours. On Debian and Ubuntu it is in the package \
             fonts-noto-color-emoji; start again after that"
        );
    }
    service.watch_liveness();
    announce(&access, &listening, token_file.as_deref()).map_err(|error| error.to_string())?;
    service.block_on(stops.come());
    tracing::info!("asked to stop");
    stop(service, listening);
    telemetry.finish();
    Ok(())
}

pub(crate) fn data_folder_or_default(chosen: Option<PathBuf>) -> Result<PathBuf, String> {
    let chosen = chosen.filter(|folder| !folder.as_os_str().is_empty());
    let folder = chosen
        .or_else(default_data_folder)
        .ok_or("there is no home folder: use --data-dir")?;
    std::path::absolute(folder).map_err(|error| error.to_string())
}

/// Never listens beyond this computer with a token that can be guessed.
fn refuse_weak_token(host: &str, token: &str) -> Result<(), String> {
    if is_loopback(host) || token.len() >= SHORTEST_TOKEN {
        return Ok(());
    }
    Err(format!(
        "refusing to listen on {host} without a pairing token (at least {SHORTEST_TOKEN} \
         characters): use --data-dir, or set UNCUT_TOKEN"
    ))
}

pub(crate) fn start_service(
    data_folder: &Path,
    telemetry: Telemetry,
    change: impl FnOnce(Options) -> Options,
) -> Result<Service, String> {
    let folder = env::var_os("UNCUT_MODULES_DIR").filter(|folder| !folder.is_empty());
    let modules = modules(folder.as_deref().map(Path::new));
    let modules = modules.map_err(|error| format!("can't read the modules: {error}"))?;
    let options = Options {
        telemetry: Some(telemetry),
        ..Options::new(data_folder, Arc::new(modules))
    };
    Service::start(change(options)).map_err(|error| format!("can't start: {error}"))
}

fn allowed_origins() -> Vec<String> {
    let listed = env::var("UNCUT_ALLOWED_ORIGINS").unwrap_or_default();
    let origins = listed.split(',').map(str::trim);
    origins
        .filter(|origin| !origin.is_empty())
        .map(str::to_string)
        .collect()
}

/// One line on stdout for the program that started this one. The token goes to stderr only.
fn announce(access: &Access, listening: &Listening, token_file: Option<&Path>) -> io::Result<()> {
    let port = listening.address().port();
    let ready = json!({ "ready": true, "port": port, "host": access.host });
    writeln!(io::stdout(), "{ready}")?;
    let public_url = env::var("UNCUT_PUBLIC_URL").ok();
    let pairing = Pairing {
        host: &access.host,
        port,
        token: &access.token,
        token_file,
        public_url: public_url.as_deref().filter(|url| !url.is_empty()),
    };
    write!(io::stderr(), "{}", pairing.text())
}

/// The signals that ask the program to stop, caught from the moment this is made.
pub(crate) struct Stops {
    terminated: Signal,
    interrupted: Signal,
    /// Its terminal or its client went away. A server may outlive its terminal (`nohup`).
    hung_up: Option<Signal>,
}

impl Stops {
    pub fn listen(service: &Service) -> io::Result<Self> {
        service.block_on(async {
            Ok(Self {
                terminated: signal(SignalKind::terminate())?,
                interrupted: signal(SignalKind::interrupt())?,
                hung_up: None,
            })
        })
    }

    pub fn or_hang_up(self, service: &Service) -> io::Result<Self> {
        let hung_up = service.block_on(async { signal(SignalKind::hangup()) })?;
        Ok(Self {
            hung_up: Some(hung_up),
            ..self
        })
    }

    pub async fn come(mut self) {
        tokio::select! {
            _ = self.terminated.recv() => {}
            _ = self.interrupted.recv() => {}
            Some(()) = async { self.hung_up.as_mut()?.recv().await } => {}
        }
    }
}

/// Closes the project. Whatever still runs after a second is left behind.
fn stop(service: Service, listening: Listening) {
    thread::spawn(|| {
        thread::sleep(TIME_TO_STOP);
        process::exit(0);
    });
    drop(listening);
    drop(service);
}

/// Development builds never meet the data of an installed Uncut.
fn default_data_folder() -> Option<PathBuf> {
    let home = env::home_dir()?;
    if cfg!(target_os = "macos") {
        let name = Channel::own().data_folder();
        return Some(home.join("Library/Application Support").join(name));
    }
    let shared = env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let shared = shared.filter(|folder| folder.is_absolute());
    let shared = shared.unwrap_or_else(|| home.join(".local/share"));
    Some(shared.join("uncut"))
}
