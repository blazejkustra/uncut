//! Which program a plugin's command is.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::Command;
use tokio::time::timeout;
use url::Url;

use crate::shipped;
use uncut_compat::trouble;

/// The first Node that runs TypeScript and has the hooks that the kit needs.
const NODE: (u32, u32) = (22, 18);
const LONGEST_VERSION: Duration = Duration::from_secs(10);

/// Where a plugin's programs are looked for, and what they are started with.
#[derive(Clone, Debug)]
pub struct Surroundings {
    /// The variables of every plugin. No key is ever among them.
    pub variables: Vec<(String, OsString)>,
    /// The kit for plugins is unpacked in here when one needs it.
    pub kit_folder: PathBuf,
}

impl Surroundings {
    fn path(&self) -> &OsStr {
        let path = self.variables.iter().find(|(name, _)| name == "PATH");
        path.map_or(OsStr::new(""), |(_, path)| path)
    }

    fn programs<'a>(&'a self, name: &'a str) -> impl Iterator<Item = PathBuf> + 'a {
        let folders = std::env::split_paths(self.path());
        let programs = folders.filter(|folder| folder.is_absolute());
        programs
            .map(move |folder| folder.join(name))
            .filter(|file| is_program(file))
    }

    pub fn find(&self, name: &str) -> Option<PathBuf> {
        self.programs(name).next()
    }
}

fn is_program(file: &Path) -> bool {
    std::fs::metadata(file)
        .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
}

#[derive(Debug)]
pub(crate) struct Program {
    pub file: PathBuf,
    /// Before the plugin's own arguments.
    pub flags: Vec<OsString>,
}

/// "node" is the user's own Node or Bun, with the kit for plugins. A path is inside the plugin's
/// folder. Everything else is looked for on PATH.
pub(crate) async fn resolve(
    command: &str,
    folder: &Path,
    around: &Surroundings,
) -> Result<Program, String> {
    if command == "node" {
        return javascript(around).await;
    }
    let file = if command.contains('/') {
        inside(command, folder)?
    } else {
        around
            .find(command)
            .ok_or_else(|| format!("{command} isn't installed (not found on PATH)"))?
    };
    Ok(Program {
        file,
        flags: Vec::new(),
    })
}

fn inside(command: &str, folder: &Path) -> Result<PathBuf, String> {
    let outside = || format!("its command {command} is outside its folder");
    let path = Path::new(command);
    let mut depth = 0;
    for part in path.components() {
        match part {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => return Err(outside()),
        }
    }
    let file = folder.join(path).canonicalize();
    let file = file.map_err(|_| format!("its command {command} isn't in its folder"))?;
    let folder = folder
        .canonicalize()
        .map_err(|error| trouble::reason(&error))?;
    if depth == 0 || file == folder || !file.starts_with(&folder) {
        return Err(outside());
    }
    Ok(file)
}

async fn javascript(around: &Surroundings) -> Result<Program, String> {
    let node = find_node(around).await;
    let bun = around.find("bun");
    let (file, flag, hook) = match (node, bun) {
        (Some(node), _) => (node, "--import", "register.ts"),
        (None, Some(bun)) => (bun, "--preload", "register-bun.ts"),
        (None, None) => return Err(needs_node()),
    };
    let kit = shipped::kit(&around.kit_folder).map_err(|error| {
        format!(
            "Uncut's plugin SDK can't be unpacked: {}",
            trouble::reason(&error)
        )
    })?;
    let hook = kit.join(hook);
    let flags = if flag == "--import" {
        let hook = Url::from_file_path(&hook)
            .map_err(|()| format!("{} isn't a full path", hook.display()))?;
        vec![flag.into(), hook.to_string().into()]
    } else {
        // Bun would otherwise fetch the packages that it doesn't find.
        vec!["--no-install".into(), flag.into(), hook.into_os_string()]
    };
    Ok(Program { file, flags })
}

fn needs_node() -> String {
    let (major, minor) = NODE;
    format!(
        "it needs Node {major}.{minor} or newer, which isn't on this computer. Install Node from \
         nodejs.org or with brew install node, then try again"
    )
}

async fn find_node(around: &Surroundings) -> Option<PathBuf> {
    for node in around.programs("node") {
        match version(&node, around).await {
            Ok(Some(version)) if version >= NODE => return Some(node),
            Ok(_) => {}
            Err(error) => tracing::debug!("{} doesn't start: {error}", node.display()),
        }
    }
    None
}

async fn version(node: &Path, around: &Surroundings) -> io::Result<Option<(u32, u32)>> {
    let mut command = Command::new(node);
    command
        .arg("--version")
        .env_clear()
        .envs(around.variables.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let said = timeout(LONGEST_VERSION, command.output()).await??;
    Ok(read_version(&String::from_utf8_lossy(&said.stdout)))
}

fn read_version(said: &str) -> Option<(u32, u32)> {
    let mut parts = said.trim().trim_start_matches('v').split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_of_node_are_compared_as_numbers() {
        assert_eq!(read_version("v24.22.2\n"), Some((24, 22)));
        assert!(read_version("v22.9.0").unwrap() < NODE);
        assert!(read_version("v22.18.0").unwrap() >= NODE);
        assert_eq!(read_version("nonsense"), None);
    }

    #[test]
    fn a_command_stays_in_its_folder() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("run.sh"), "").unwrap();
        std::os::unix::fs::symlink("/bin/sh", folder.path().join("sh")).unwrap();
        assert!(inside("./run.sh", folder.path()).is_ok());
        for outside in ["/bin/sh", "../run.sh", "./x/../../run.sh", "./sh", "./"] {
            let problem = inside(outside, folder.path()).unwrap_err();
            assert_eq!(
                problem,
                format!("its command {outside} is outside its folder")
            );
        }
        let problem = inside("./missing", folder.path()).unwrap_err();
        assert_eq!(problem, "its command ./missing isn't in its folder");
    }
}
