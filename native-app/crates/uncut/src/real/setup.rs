use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};

use uncut_media::tools::{Tools, tool_environment};
use uncut_ui::setup::{Program, ProgramKind, ProgramState, Setup, SetupOrder, SetupState};

type Tell = Arc<dyn Fn(Arc<SetupState>) + Send + Sync>;

/// What is installed here. Agents, keys and plugins aren't looked for in this build.
#[derive(Default)]
pub struct Mac(Mutex<Option<Tell>>);

impl Mac {
    /// Looks on a thread of its own, since it starts a program.
    fn look(&self) {
        let tell = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(tell) = tell.clone() {
            std::thread::spawn(move || tell(Arc::new(state(ffmpeg()))));
        }
    }
}

fn state(ffmpeg: ProgramState) -> SetupState {
    let agent = |id, name, page| Program {
        id,
        name,
        kind: ProgramKind::Agent,
        state: ProgramState::Checking,
        page,
    };
    SetupState {
        programs: vec![
            agent("claude", "Claude Code", "https://claude.com/claude-code"),
            agent("codex", "Codex", "https://developers.openai.com/codex"),
            Program {
                id: "ffmpeg",
                name: "FFmpeg",
                kind: ProgramKind::Tool,
                state: ffmpeg,
                page: "https://ffmpeg.org/download.html",
            },
        ],
        ..SetupState::default()
    }
}

/// "8.0" from "ffmpeg version 8.0 Copyright…".
fn ffmpeg() -> ProgramState {
    let tools = Tools::find_in(&super::program_path());
    let Ok(program) = tools.ffmpeg() else {
        return ProgramState::Missing;
    };
    let Ok(output) = version_of(program, std::env::vars_os()).output() else {
        return ProgramState::Missing;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.split_whitespace().nth(2).unwrap_or_default();
    ProgramState::Ready(version.to_string())
}

/// The keys in our environment aren't for it.
fn version_of(
    program: &Path,
    variables: impl IntoIterator<Item = (OsString, OsString)>,
) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .envs(tool_environment(variables))
        .arg("-version");
    command
}

impl Setup for Mac {
    fn watch(&self, tell: Box<dyn Fn(Arc<SetupState>) + Send + Sync>) {
        let tell: Tell = tell.into();
        tell(Arc::new(state(ProgramState::Checking)));
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(tell);
        self.look();
    }

    fn order(&self, order: SetupOrder) {
        if order == SetupOrder::CheckPrograms {
            self.look();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_program_that_is_looked_at_gets_no_keys() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("ffmpeg");
        fs::write(&program, "#!/bin/sh\n/usr/bin/env | /usr/bin/cut -d= -f1\n").unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let variables = ["LANG", "OPENAI_API_KEY", "AWS_REGION"];
        let variables = variables.map(|name| (name.into(), "x".into()));
        let output = version_of(&program, variables).output().unwrap();
        let names = String::from_utf8(output.stdout).unwrap();
        let of_the_shell = ["PWD", "SHLVL", "_", "PATH"];
        let names: Vec<_> = names
            .lines()
            .filter(|name| !of_the_shell.contains(name))
            .collect();
        assert_eq!(names, ["LANG"]);
    }
}
