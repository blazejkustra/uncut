use std::env;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, anyhow};
use serde_json::Value;
use uncut_media::remote::Reach;
use uncut_server::{Options, SoundPlaces};

const SERVES: &str = "UNCUT_JUDGE_SERVES";
const SOUNDS: &str = "UNCUT_JUDGE_SOUNDS";
/// Plays Claude Code in the TypeScript app's tests.
const FAKE_CLAUDE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../test/helpers/fake-claude.ts"
);
/// Plays yt-dlp there.
const FAKE_YT_DLP: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../test/helpers/fake-yt-dlp.ts"
);
pub const TOKEN: &str = "the-token-of-the-protocol-judge";

/// Whether this process was started by `Server::start` to be the server.
pub fn is_asked_to_serve() -> bool {
    env::var_os(SERVES).is_some()
}

/// The sources of the sounds are a server of the judge, and the Music app is that of its home.
pub fn with_sounds_of_the_judge(options: Options) -> Options {
    let address = env::var(SOUNDS).unwrap_or_default();
    Options {
        sound_places: SoundPlaces {
            openverse: address.clone(),
            freesound: address,
            reach: Reach::LoopbackAsPublic,
            music: env::var_os("HOME").map(|home| Path::new(&home).join("Music")),
            ..options.sound_places
        },
        ..options
    }
}

/// What the servers of a session find around them.
pub struct Around {
    /// protocol/ of the judge's folder.
    pub judge: PathBuf,
    /// With the server's data in it.
    pub home: PathBuf,
    /// The first place where programs are looked for.
    pub programs: PathBuf,
    /// The files of media.json.
    pub media: PathBuf,
    /// The address of the source of sounds.
    pub sounds: String,
}

impl Around {
    /// A script of the session with what the stand-in for yt-dlp has to know: the server gives the
    /// programs it starts none of its own variables.
    pub fn script(&self, text: &str) -> String {
        let variables = [
            ("FAKE_YTDLP_PROGRAM", FAKE_YT_DLP.into()),
            ("FAKE_YTDLP_VIDEO", self.media.join("pattern.mp4")),
            ("FAKE_YTDLP_AUDIO", self.media.join("music.wav")),
            ("FAKE_YTDLP_TITLE", "Sunset: over/the sea".into()),
        ];
        let exports =
            variables.map(|(name, value)| format!("export {name}='{}'\n", value.display()));
        text.replacen('\n', &format!("\n{}", exports.concat()), 1)
    }
}

/// A server in its own process, with its data in a folder of its home. It is stopped when this is
/// dropped.
pub struct Server {
    process: Child,
    pub port: u16,
}

impl Server {
    /// With the plugins of the judge's folder and without the user's keys and Claude Code.
    pub fn start(program: Option<&Path>, around: &Around, data: &str) -> Result<Self> {
        let given = env::var_os("PATH").unwrap_or_default();
        let folders = [around.programs.clone()]
            .into_iter()
            .chain(env::split_paths(&given));
        let mut command = match program {
            Some(program) => Command::new(program),
            None => Command::new(env::current_exe()?),
        };
        let mut process = command
            .env(SERVES, "1")
            .env("HOME", &around.home)
            .env("PATH", env::join_paths(folders)?)
            .env("UNCUT_TOKEN", TOKEN)
            .env("UNCUT_KEYS", "memory")
            .env("UNCUT_SHELL_ENV", "off")
            .env("UNCUT_CLAUDE", FAKE_CLAUDE)
            .env("UNCUT_PLUGINS_DIR", around.judge.join("plugins"))
            .env(SOUNDS, &around.sounds)
            .env_remove("UNCUT_PORT")
            .env_remove("UNCUT_MODULES_DIR")
            .arg("--data-dir")
            .arg(around.home.join(data))
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdout = process.stdout.take().context("no output")?;
        let port = ready_port(BufReader::new(stdout));
        let mut server = Self { process, port: 0 };
        server.port = port?;
        Ok(server)
    }

    pub fn pid(&self) -> u32 {
        self.process.id()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn ready_port(mut output: impl BufRead) -> Result<u16> {
    let mut line = String::new();
    output.read_line(&mut line)?;
    let ready: Value = serde_json::from_str(&line).context("the server didn't start")?;
    let port = ready["port"].as_u64().and_then(|port| port.try_into().ok());
    port.ok_or_else(|| anyhow!("no port in {line:?}"))
}
