use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::{fs, io};

use serde_json::json;

use super::{ClaudeSkill, OF_PROJECT, files, text};

/// Writes the skills as plugins into `root`: a folder for each plugin with its manifest and its
/// skills, and links to the skills' other files. A project's skills get copies, so that a link in
/// them leads nowhere. The folders of the plugins.
pub fn write_plugins(root: &Path, skills: &[ClaudeSkill]) -> io::Result<Vec<PathBuf>> {
    let mut plugins: Vec<PathBuf> = Vec::new();
    for skill in skills {
        let plugin = root.join(&skill.plugin);
        if !plugins.contains(&plugin) {
            fs::create_dir_all(plugin.join(".claude-plugin"))?;
            fs::create_dir(plugin.join("skills"))?;
            let about = "The user's Claude Code skills, for Uncut's agent.";
            let manifest = json!({ "name": skill.plugin, "description": about });
            fs::write(
                plugin.join(".claude-plugin/plugin.json"),
                manifest.to_string(),
            )?;
            plugins.push(plugin.clone());
        }
        write_skill(&plugin.join("skills").join(&skill.name), skill)?;
    }
    Ok(plugins)
}

fn write_skill(to: &Path, skill: &ClaudeSkill) -> io::Result<()> {
    fs::create_dir(to)?;
    let text = text::plain(&skill.text, &skill.name, skill.is_own());
    fs::write(to.join("SKILL.md"), text)?;
    if skill.plugin == OF_PROJECT {
        return files::copy(&files::read(&skill.folder), &skill.folder, to);
    }
    for entry in fs::read_dir(&skill.folder)?.flatten() {
        let name = entry.file_name();
        if !name.eq_ignore_ascii_case("skill.md") {
            symlink(entry.path(), to.join(name))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_has_nothing_but_skills() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("cut");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("skill.md"), "").unwrap();
        fs::write(source.join("notes.txt"), "notes").unwrap();
        let skill = ClaudeSkill {
            id: "cut".to_string(),
            plugin: "user".to_string(),
            name: "cut".to_string(),
            description: String::new(),
            folder: source,
            text: "---\nhooks: x\n---\nCut.".to_string(),
        };
        let root = folder.path().join("plugins");
        let plugins = write_plugins(&root, &[skill]).unwrap();
        assert_eq!(plugins, [root.join("user")]);
        let written = plugins[0].join("skills/cut");
        let text = fs::read_to_string(written.join("SKILL.md")).unwrap();
        assert_eq!(text, "---\nname: \"cut\"\n---\nCut.");
        assert_eq!(
            fs::read_to_string(written.join("notes.txt")).unwrap(),
            "notes"
        );
    }
}
