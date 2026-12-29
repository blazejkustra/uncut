//! Asks a program one short question. Whatever it does, the answer comes in time and is short.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncReadExt as _;
use tokio::process::Command;
use tokio::time::{Instant, timeout_at};
use uncut_agent::environment::{Variables, give};
use uncut_compat::trouble;
use uncut_plugins::Group;

pub const PATIENCE: Duration = Duration::from_secs(6);
const MOST_OUTPUT: usize = 200_000;
/// A program it leaves behind may hold its output open.
const AFTER_EXIT: Duration = Duration::from_millis(300);
const LONGEST_VERSION: usize = 32;

pub fn command(program: &Path, arguments: &[&str], variables: &Variables) -> Command {
    let mut command = Command::new(program);
    give(&mut command, variables);
    command
        .args(arguments)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    command
}

/// What it printed, also when it says that it failed.
pub async fn printed(mut command: Command) -> Result<(String, Option<i32>), String> {
    let until = Instant::now() + PATIENCE;
    let late = || {
        format!(
            "Found, but it didn't answer within {} s.",
            PATIENCE.as_secs()
        )
    };
    let mut group = Group::start(&mut command)
        .map_err(|error| format!("Couldn't run it: {}.", trouble::reason(&error)))?;
    let Some(mut output) = group.child().stdout.take() else {
        return Err("Couldn't run it.".to_string());
    };
    let mut said = Vec::new();
    let mut status = None;
    let mut until_read = until;
    loop {
        tokio::select! {
            read = timeout_at(until_read, output.read_buf(&mut said)) => match read {
                Ok(Ok(0) | Err(_)) => break,
                Ok(Ok(_)) if said.len() > MOST_OUTPUT => {
                    return Err("Found, but it printed far more than was asked.".to_string());
                }
                Ok(Ok(_)) => {}
                Err(_) if status.is_some() => break,
                Err(_) => return Err(late()),
            },
            ended = group.child().wait(), if status.is_none() => {
                status = ended.ok();
                until_read = until.min(Instant::now() + AFTER_EXIT);
            }
        }
    }
    let status = match status {
        Some(status) => status,
        None => match timeout_at(until, group.child().wait()).await {
            Ok(Ok(status)) => status,
            _ => return Err(late()),
        },
    };
    Ok((String::from_utf8_lossy(&said).into_owned(), status.code()))
}

/// The version that `arguments` make it print.
pub async fn version(
    program: &Path,
    arguments: &[&str],
    variables: &Variables,
) -> Result<Option<String>, String> {
    let (text, code) = printed(command(program, arguments, variables)).await?;
    match code {
        Some(0) => Ok(version_in(&text)),
        Some(code) => Err(format!("Found, but it failed (exit code {code}).")),
        None => Err("Found, but it was stopped.".to_string()),
    }
}

/// "2.4.1" from "2.4.1 (Claude Code)", "codex-cli 0.164.0" or "ffmpeg version 8.0-full Copyright".
fn version_in(text: &str) -> Option<String> {
    let is_of_version = |letter: char| letter.is_ascii_alphanumeric() || ".-_".contains(letter);
    let mut words = text.split(|letter| !is_of_version(letter));
    let version = words.find_map(|word| {
        let word = &word[word.find(|letter: char| letter.is_ascii_digit())?..];
        let (_, after) = word.split_once('.')?;
        after
            .starts_with(|letter: char| letter.is_ascii_digit())
            .then_some(word)
    });
    version.map(|it| it.chars().take(LONGEST_VERSION).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_found_among_other_words() {
        let version = |text| version_in(text).unwrap_or_default();
        assert_eq!(version("2.4.1 (Claude Code)"), "2.4.1");
        assert_eq!(version("codex-cli 0.164.0\n"), "0.164.0");
        assert_eq!(
            version("ffmpeg version n8.0-full Copyright (c) 2000"),
            "8.0-full"
        );
        assert_eq!(version("hello"), "");
    }
}
