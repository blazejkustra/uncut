//! Runs a command where the user sees it and can answer it: in a window of Terminal.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use uncut_media::tools::tool_environment;

/// A shell of the user's own, so that it finds what their Terminal finds.
fn script(name: &str, command: &str) -> String {
    let program = command.split_whitespace().next().unwrap_or_default();
    let needs = match program {
        "brew" => "Homebrew, from https://brew.sh",
        "npm" => "Node.js, from https://nodejs.org",
        _ => "a program that isn't on this Mac",
    };
    format!(
        "#!/bin/zsh -il\n\
         clear\n\
         print 'Uncut runs this for {name}:\\n\\n  {command}\\n'\n\
         if ! command -v {program} >/dev/null; then\n\
         \x20 print 'It needs {program}: {needs}. Get that first, then try again in Uncut.'\n\
         \x20 exit 1\n\
         fi\n\
         if {command}; then\n\
         \x20 print '\\nDone. You can close this window and go back to Uncut.'\n\
         else\n\
         \x20 print '\\nIt did not work. What it says above tells why.'\n\
         fi\n"
    )
}

fn write(folder: &Path, name: &str, command: &str) -> io::Result<PathBuf> {
    let folder = folder.join("setup");
    fs::create_dir_all(&folder)?;
    let file = folder.join(format!("{name}.command"));
    fs::write(&file, script(name, command))?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o700))?;
    Ok(file)
}

/// macOS opens such a file with the terminal the user chose for it. `opens` is off in tests.
pub fn run(folder: &Path, name: &str, command: &str, opens: bool) -> io::Result<()> {
    let file = write(folder, name, command)?;
    if !opens {
        return Ok(());
    }
    let mut open = Command::new("/usr/bin/open");
    open.env_clear().envs(tool_environment(std::env::vars_os()));
    let opened = open.arg(&file).stdin(Stdio::null()).status()?;
    match opened.success() {
        true => Ok(()),
        false => Err(io::Error::other("macOS didn't open Terminal")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_shows_its_command_and_says_what_it_needs() {
        let folder = tempfile::tempdir().unwrap();
        let command = "no-such-program install it";
        let file = write(folder.path(), "FFmpeg", command).unwrap();
        let ran = Command::new("/bin/zsh").arg("-f").arg(&file).output();
        let said = String::from_utf8(ran.unwrap().stdout).unwrap();
        assert!(said.contains(command), "{said}");
        assert!(said.contains("It needs no-such-program"), "{said}");
        let file = write(folder.path(), "FFmpeg", "true").unwrap();
        let ran = Command::new("/bin/zsh").arg("-f").arg(&file).output();
        let said = String::from_utf8(ran.unwrap().stdout).unwrap();
        assert!(said.contains("Done."), "{said}");
    }
}
