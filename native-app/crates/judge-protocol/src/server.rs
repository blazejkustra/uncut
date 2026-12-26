use std::env;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Stdio};

use anyhow::{Context, Result, anyhow};
use serde_json::Value;

const SERVES: &str = "UNCUT_JUDGE_SERVES";
/// Plays Claude Code in the TypeScript app's tests.
const FAKE_CLAUDE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../test/helpers/fake-claude.ts"
);
pub const TOKEN: &str = "the-token-of-the-protocol-judge";

/// Whether this process was started by `Server::start` to be the server.
pub fn is_asked_to_serve() -> bool {
    env::var_os(SERVES).is_some()
}

/// A server in its own process, with its data in a folder of its home. It is stopped when this is
/// dropped.
pub struct Server {
    process: Child,
    pub port: u16,
}

impl Server {
    /// With the plugins of the judge's folder and without the user's keys and Claude Code.
    pub fn start(program: Option<&Path>, judge: &Path, home: &Path, data: &str) -> Result<Self> {
        let mut command = match program {
            Some(program) => Command::new(program),
            None => Command::new(env::current_exe()?),
        };
        let mut process = command
            .env(SERVES, "1")
            .env("HOME", home)
            .env("UNCUT_TOKEN", TOKEN)
            .env("UNCUT_KEYS", "memory")
            .env("UNCUT_SHELL_ENV", "off")
            .env("UNCUT_CLAUDE", FAKE_CLAUDE)
            .env("UNCUT_PLUGINS_DIR", judge.join("plugins"))
            .env_remove("UNCUT_PORT")
            .env_remove("UNCUT_MODULES_DIR")
            .arg("--data-dir")
            .arg(home.join(data))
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
