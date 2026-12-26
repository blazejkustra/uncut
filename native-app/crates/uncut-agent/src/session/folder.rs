//! The folder a session has for its settings, and what is left of sessions whose Uncut was killed.

use std::ffi::OsStr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::{fs, io};

use rustix::process::{Pid, Signal, kill_process_group, test_kill_process};
use tempfile::TempDir;
use tokio::process::Command;

const PREFIX: &str = "uncut-agent-";
pub const TOOLS_FILE: &str = "mcp.json";
/// The number of the process of a Codex that was started from here.
pub const CODEX_FILE: &str = "codex.pid";

/// Readable for this user only. It goes when it is dropped.
pub fn make() -> io::Result<TempDir> {
    make_in(&std::env::temp_dir())
}

pub fn make_in(folder: &Path) -> io::Result<TempDir> {
    let prefix = format!("{PREFIX}{}-", std::process::id());
    let folder = tempfile::Builder::new()
        .prefix(&prefix)
        .tempdir_in(folder)?;
    fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o700))?;
    Ok(folder)
}

/// Writes a file that nobody else may read.
pub fn write_private(file: &Path, text: &str) -> io::Result<()> {
    let options = &mut fs::OpenOptions::new();
    let mut file = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?;
    io::Write::write_all(&mut file, text.as_bytes())
}

/// Ends agents of an Uncut that is gone and removes their folders.
pub async fn clean_up() {
    let left = tokio::task::spawn_blocking(|| {
        let mut places = vec![std::env::temp_dir(), PathBuf::from("/tmp")];
        places.dedup();
        places
            .iter()
            .flat_map(|place| left_over(place))
            .collect::<Vec<_>>()
    });
    let left = left.await.unwrap_or_default();
    if left.is_empty() {
        return;
    }
    let listed = Command::new("ps")
        .args(["-axo", "pid=,pgid=,args="])
        .env_clear()
        .output()
        .await;
    let listed = listed.map(|output| output.stdout).unwrap_or_default();
    let listed = String::from_utf8_lossy(&listed).into_owned();
    let cleaned = tokio::task::spawn_blocking(move || {
        for folder in left {
            groups_of(&folder, &listed).for_each(end);
            let _ = fs::remove_dir_all(folder);
        }
    });
    let _ = cleaned.await;
}

fn end(group: Pid) {
    let _ = kill_process_group(group, Signal::KILL);
}

fn left_over(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path())
        .filter(|path| is_left_over(path))
        .collect()
}

fn is_left_over(path: &Path) -> bool {
    let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
    let owner = name
        .strip_prefix(PREFIX)
        .and_then(|name| name.split_once('-'));
    let owner = owner.and_then(|(owner, _)| Pid::from_raw(owner.parse().ok()?));
    owner.is_some_and(|owner| !is_alive(owner))
}

fn is_alive(process: Pid) -> bool {
    !matches!(test_kill_process(process), Err(error) if error == rustix::io::Errno::SRCH)
}

/// Found by the folder in their arguments, so that a process that only has the number of an old
/// one is never ended.
fn groups_of(folder: &Path, listed: &str) -> impl Iterator<Item = Pid> {
    let tools = folder.join(TOOLS_FILE).display().to_string();
    let codex = fs::read_to_string(folder.join(CODEX_FILE)).ok();
    listed.lines().filter_map(move |line| {
        let (process, rest) = line.trim_start().split_once(char::is_whitespace)?;
        let (group, arguments) = rest.trim_start().split_once(char::is_whitespace)?;
        let is_codex = codex.as_deref().map(str::trim) == Some(process)
            && arguments.contains("codex")
            && arguments.contains("app-server");
        let is_of_folder = is_codex || arguments.contains(&tools);
        Pid::from_raw(group.parse().ok()?).filter(|_| is_of_folder)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_processes_of_the_folder_are_found() {
        let folder = make().unwrap();
        let tools = folder.path().join(TOOLS_FILE);
        write_private(&folder.path().join(CODEX_FILE), "40").unwrap();
        let listed = format!(
            "   20    20 claude -p --mcp-config {}\n   30    30 claude -p\n   40    40 /bin/codex app-server\n   41    41 /bin/codex app-server\n",
            tools.display()
        );
        let groups: Vec<_> = groups_of(folder.path(), &listed)
            .map(|it| it.as_raw_nonzero().get())
            .collect();
        assert_eq!(groups, [20, 40]);
    }

    #[test]
    fn a_folder_is_left_over_only_without_its_uncut() {
        let folder = make().unwrap();
        assert!(!is_left_over(folder.path()));
        assert!(is_left_over(Path::new("/tmp/uncut-agent-99999999-abc")));
        assert!(!is_left_over(Path::new("/tmp/uncut-agent-x-abc")));
    }
}
