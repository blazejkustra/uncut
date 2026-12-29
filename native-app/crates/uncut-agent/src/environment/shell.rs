//! What the user's login shell knows and an app started from the Dock doesn't.

use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;
use tokio::time::{Instant, timeout_at};

use super::{Shell, Variables, codex, give, path};
use crate::process::Group;

const LONGEST: Duration = Duration::from_secs(4);
/// The shell may leave a program behind that keeps its output open.
const AFTER_EXIT: Duration = Duration::from_millis(200);
const LARGEST_OUTPUT: usize = 1024 * 1024;

const PATH_START: &str = "__UNCUT_PATH_START__";
const PATH_END: &str = "__UNCUT_PATH_END__";
const VARIABLES_START: &str = "__UNCUT_AUTH_START__";
const VARIABLES_END: &str = "__UNCUT_AUTH_END__";

/// The usual folders stand in for a shell that hangs, fails or prints nonsense.
pub(super) async fn ask(own: &Variables) -> Shell {
    let output = run(own).await.unwrap_or_default();
    let known = path_in(&output);
    let mut said = own.only(|name| name == "HOME" || name == "CODEX_HOME");
    said.add(variables_in(&output));
    let home = own.home();
    let nvm = own.get("NVM_DIR").filter(|folder| !folder.is_empty());
    let nvm = nvm.map_or_else(|| home.join(".nvm"), Into::into);
    let usual = path::usual_folders(&home, &nvm);
    let own_path = own.text("PATH").unwrap_or_default();
    Shell {
        is_done: true,
        path: Some(path::merge([known.unwrap_or_default(), own_path, &usual])),
        sign_in: said.sign_in(),
        codex: codex::sign_in(&said),
    }
}

async fn run(own: &Variables) -> Option<String> {
    let shell = own.text("SHELL").filter(|shell| shell.starts_with('/'));
    let mut command = Command::new(shell.unwrap_or("/bin/zsh"));
    command.arg("-ilc").arg(format!(
        "printf '%s' '{PATH_START}'; printenv PATH; printf '%s\\n' '{PATH_END}'; \
         printf '%s' '{VARIABLES_START}'; env -0; printf '%s\\n' '{VARIABLES_END}'; true"
    ));
    give(&mut command, &without_keys(own));
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let until = Instant::now() + LONGEST;
    let mut group = Group::start(&mut command).ok()?;
    let mut output = Vec::new();
    let mut pipe = group.child().stdout.take()?;
    let has_ended = tokio::select! {
        has_ended = read(&mut pipe, &mut output, until) => has_ended,
        exited = timeout_at(until, group.child().wait()) => exited.is_ok(),
    };
    if has_ended {
        read(&mut pipe, &mut output, Instant::now() + AFTER_EXIT).await;
    }
    group.kill();
    has_ended.then(|| String::from_utf8_lossy(&output).into_owned())
}

/// Reads to the end. False when it took too long or was too much.
async fn read(pipe: &mut (impl AsyncRead + Unpin), output: &mut Vec<u8>, until: Instant) -> bool {
    loop {
        match timeout_at(until, pipe.read_buf(output)).await {
            Ok(Ok(0)) => return true,
            Ok(Ok(_)) if output.len() <= LARGEST_OUTPUT => {}
            _ => return false,
        }
    }
}

fn without_keys(own: &Variables) -> Variables {
    own.only(|name| !super::may_sign_in(name) && !super::is_a_key(name))
}

fn between<'a>(output: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let (_, rest) = output.split_once(start)?;
    rest.split_once(end).map(|(inside, _)| inside)
}

/// Anything but absolute folders is noise from the shell's own files.
fn path_in(output: &str) -> Option<&str> {
    let path = between(output, PATH_START, PATH_END)?.trim();
    let is_path = |folder: &str| folder.is_empty() || folder.starts_with('/');
    (!path.is_empty() && path.split(':').all(is_path)).then_some(path)
}

fn variables_in(output: &str) -> Variables {
    let all = between(output, VARIABLES_START, VARIABLES_END).unwrap_or_default();
    let pairs = all.split('\0').filter_map(|pair| pair.split_once('='));
    pairs.filter(|(name, _)| !name.is_empty()).collect()
}
