use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use tokio::process::Command;
use uncut_compat::json;

use super::{ClaudeSkill, OF_PROJECT, OF_USER, SYNCED, text};
use crate::environment::{Variables, give};
use crate::js::patterns;

const LONGEST_LISTING: Duration = Duration::from_secs(5);

patterns! {
    NAME = r"^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledPlugin {
    pub name: String,
    pub folder: PathBuf,
}

/// Where to look.
#[derive(Clone, Debug)]
pub struct Places<'a> {
    /// With links followed.
    pub project: &'a Path,
    pub home: &'a Path,
    /// Claude Code's own folder, and whether the user chose it.
    pub claude: &'a Path,
    pub is_claude_moved: bool,
}

/// Every skill Claude Code would load in this folder. Of two with one name the first counts.
pub fn find(places: &Places<'_>, plugins: &[InstalledPlugin]) -> Vec<ClaudeSkill> {
    let mut found: Vec<ClaudeSkill> = Vec::new();
    let of_projects = project_folders(places.project, places.home);
    let of_projects = of_projects.into_iter().map(|folder| (folder, OF_PROJECT));
    let of_user = (places.claude.join("skills"), OF_USER);
    let synced = synced_folder(places).map(|folder| (folder, SYNCED));
    let of_plugins = plugins.iter().filter(|plugin| {
        NAME.is_match(&plugin.name) && ![OF_USER, OF_PROJECT, SYNCED].contains(&&*plugin.name)
    });
    let of_plugins = of_plugins.map(|plugin| (plugin.folder.join("skills"), &*plugin.name));
    let folders = of_projects.chain([of_user]).chain(synced).chain(of_plugins);
    for (folder, plugin) in folders {
        for skill in skills_in(&folder, plugin) {
            let is_known = found
                .iter()
                .any(|known| known.plugin == plugin && known.name == skill.name);
            if is_known {
                continue;
            }
            let is_short = skill.is_own() && !found.iter().any(|known| known.id == skill.name);
            let id = if is_short {
                skill.name.clone()
            } else {
                skill.full_name()
            };
            found.push(ClaudeSkill { id, ..skill });
        }
    }
    found
}

fn skills_in(folder: &Path, plugin: &str) -> Vec<ClaudeSkill> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
    let mut names: Vec<_> = names.filter(|name| NAME.is_match(name)).collect();
    names.sort_by(|a, b| uncut_compat::text::compare(a, b));
    let skills = names.into_iter().filter_map(|name| {
        let folder = folder.join(&name).canonicalize().ok()?;
        let text = fs::read(folder.join("SKILL.md")).ok()?;
        let text = String::from_utf8_lossy(&text).into_owned();
        Some(ClaudeSkill {
            id: String::new(),
            plugin: plugin.to_string(),
            name,
            description: text::description(&text),
            folder,
            text,
        })
    });
    skills.collect()
}

/// From the project up to the home folder, which isn't one of them. A project outside of it has
/// none: anyone could have put skills there.
fn project_folders(project: &Path, home: &Path) -> Vec<PathBuf> {
    let inside = project
        .ancestors()
        .take_while(|folder| *folder != home && folder.starts_with(home));
    inside.map(|folder| folder.join(".claude/skills")).collect()
}

/// Where Claude Code keeps the skills of the account that is signed in.
fn synced_folder(places: &Places<'_>) -> Option<PathBuf> {
    let folder = if places.is_claude_moved {
        places.claude
    } else {
        places.home
    };
    let config = fs::read_to_string(folder.join(".claude.json")).ok()?;
    let account = &json::parse(&config).ok()?["oauthAccount"];
    let id = |key: &str| account[key].as_str().filter(|id| NAME.is_match(id));
    let name = format!("{}_{}", id("organizationUuid")?, id("accountUuid")?);
    Some(places.claude.join("skills/synced").join(name))
}

/// The plugins the user switched on in Claude Code, as it lists them itself. None when it can't.
pub async fn enabled_plugins(program: &Path, environment: &Variables) -> Vec<InstalledPlugin> {
    let mut command = Command::new(program);
    command
        .args(["plugin", "list", "--json"])
        .kill_on_drop(true);
    command.stdin(std::process::Stdio::null());
    give(&mut command, environment);
    let listed = tokio::time::timeout(LONGEST_LISTING, command.output()).await;
    match listed {
        Ok(Ok(output)) if output.status.success() => {
            plugins_in(&String::from_utf8_lossy(&output.stdout))
        }
        _ => Vec::new(),
    }
}

fn plugins_in(listed: &str) -> Vec<InstalledPlugin> {
    let listed = json::parse(listed).unwrap_or_default();
    let enabled = listed
        .as_array()
        .into_iter()
        .flatten()
        .filter(|plugin| plugin["enabled"] == true);
    let plugins = enabled.filter_map(|plugin: &Value| {
        let id = plugin["id"].as_str()?;
        let folder = PathBuf::from(plugin["installPath"].as_str()?);
        folder.is_dir().then(|| InstalledPlugin {
            name: id.split('@').next().unwrap_or(id).to_string(),
            folder,
        })
    });
    plugins.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_skill(folder: &Path, name: &str) {
        fs::create_dir_all(folder.join(name)).unwrap();
        fs::write(
            folder.join(name).join("SKILL.md"),
            "---\ndescription: d\n---\n",
        )
        .unwrap();
    }

    #[test]
    fn the_nearest_skill_of_a_name_wins() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let project = home.join("films/a.uncut");
        write_skill(&project.join(".claude/skills"), "cut");
        write_skill(&home.join("films/.claude/skills"), "cut");
        write_skill(&home.join(".claude/skills"), "cut");
        write_skill(&home.join(".claude/skills"), "mix");
        write_skill(&home.join("plugin/skills"), "mix");
        let places = Places {
            project: &project,
            home: &home,
            claude: &home.join(".claude"),
            is_claude_moved: false,
        };
        let plugin = InstalledPlugin {
            name: "extra".to_string(),
            folder: home.join("plugin"),
        };
        let found = find(&places, &[plugin]);
        let ids: Vec<_> = found.iter().map(|skill| skill.id.as_str()).collect();
        assert_eq!(ids, ["cut", "user:cut", "mix", "extra:mix"]);
        assert!(found[0].folder.starts_with(&project));
    }

    #[test]
    fn a_project_outside_the_home_folder_brings_no_skills() {
        assert!(project_folders(Path::new("/tmp/a.uncut"), Path::new("/Users/a")).is_empty());
        assert!(project_folders(Path::new("/Users/a"), Path::new("/Users/a")).is_empty());
    }
}
