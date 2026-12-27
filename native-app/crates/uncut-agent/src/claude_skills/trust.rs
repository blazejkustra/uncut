//! Whether a project's own skills may load. A downloaded project could bring its own, so the user is
//! asked once for each project, and again when one of its skills changed.

use std::path::Path;
use std::{fs, io};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use uncut_compat::json;
use uncut_protocol::{AskedSkill, ProjectSkillsAsk, SkillFile};
use uncut_store::write_atomic;

use super::files::{self, SkillFiles};
use super::{ClaudeSkill, OF_PROJECT};
use crate::js::cut;

const FILE: &str = "claude-skill-trust.json";

const LONGEST_SHOWN: usize = 4000;

fn shown(skill: &ClaudeSkill, files: &SkillFiles) -> AskedSkill {
    let of_file = |file: &files::SkillFile| SkillFile {
        path: file.path.display().to_string(),
        bytes: file.bytes,
    };
    AskedSkill {
        name: skill.name.clone(),
        description: skill.description.clone(),
        folder: skill.folder.display().to_string(),
        instructions: cut(&skill.text, LONGEST_SHOWN),
        files: files.files.iter().map(of_file).collect(),
        left_out: files
            .links
            .iter()
            .map(|link| link.display().to_string())
            .collect(),
        problem: files.problem.clone(),
    }
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Changes with the name of any of the skills, with its text and with every file beside it.
fn key_of(skills: &[(&ClaudeSkill, SkillFiles)]) -> String {
    let line = |(skill, files): &(&ClaudeSkill, SkillFiles)| {
        format!("{}:{}:{}", skill.name, hash(&skill.text), files.digest)
    };
    let mut lines: Vec<_> = skills.iter().map(line).collect();
    lines.sort_by(|a, b| uncut_compat::text::compare(a, b));
    hash(&lines.join("\n"))[..32].to_string()
}

fn answers(data_folder: &Path) -> Map<String, Value> {
    let text = fs::read_to_string(data_folder.join(FILE)).unwrap_or_default();
    match json::parse(&text) {
        Ok(Value::Object(answers)) => answers,
        _ => Map::new(),
    }
}

/// The skills a session may load, and those it may not because nobody was asked yet. One whose
/// folder couldn't be read to its end never loads.
pub fn trusted(
    mut all: Vec<ClaudeSkill>,
    data_folder: &Path,
    project: &Path,
) -> (Vec<ClaudeSkill>, Option<ProjectSkillsAsk>) {
    let of_project = all.iter().filter(|skill| skill.plugin == OF_PROJECT);
    let of_project: Vec<_> = of_project
        .map(|skill| (skill, files::read(&skill.folder)))
        .collect();
    if of_project.is_empty() {
        return (all, None);
    }
    let key = key_of(&of_project);
    let asked = ProjectSkillsAsk {
        key: key.clone(),
        names: of_project
            .iter()
            .map(|(skill, _)| skill.name.clone())
            .collect(),
        skills: of_project
            .iter()
            .map(|(skill, files)| shown(skill, files))
            .collect(),
    };
    let answers = answers(data_folder);
    let answer = answers
        .get(&*project.to_string_lossy())
        .filter(|answer| answer["key"] == *key);
    match answer.map(|answer| answer["load"] == true) {
        Some(true) => {
            let is_whole = |skill: &ClaudeSkill| {
                let mut asked = asked.skills.iter();
                let found = asked.find(|it| Path::new(&it.folder) == skill.folder);
                found.is_none_or(|asked| asked.problem.is_none())
            };
            all.retain(|skill| skill.plugin != OF_PROJECT || is_whole(skill));
            (all, None)
        }
        Some(false) => (without_project(all), None),
        None => (without_project(all), Some(asked)),
    }
}

fn without_project(mut skills: Vec<ClaudeSkill>) -> Vec<ClaudeSkill> {
    skills.retain(|skill| skill.plugin != OF_PROJECT);
    skills
}

/// Keeps the user's answer.
pub fn answer(data_folder: &Path, project: &Path, key: &str, load: bool) -> io::Result<()> {
    let mut answers = answers(data_folder);
    answers.insert(
        project.display().to_string(),
        json!({ "key": key, "load": load }),
    );
    fs::create_dir_all(data_folder)?;
    let text = json::stringify_pretty(&Value::Object(answers), 2);
    write_atomic(&data_folder.join(FILE), &(text + "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(plugin: &str, text: &str, folder: &Path) -> ClaudeSkill {
        ClaudeSkill {
            id: "cut".to_string(),
            plugin: plugin.to_string(),
            name: "cut".to_string(),
            description: String::new(),
            folder: folder.to_path_buf(),
            text: text.to_string(),
        }
    }

    #[test]
    fn a_changed_file_beside_a_skill_asks_again() {
        let data = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let script = folder.path().join("scripts/run.sh");
        fs::create_dir(folder.path().join("scripts")).unwrap();
        fs::write(&script, "echo one").unwrap();
        let project = Path::new("/p");
        let all = || {
            vec![skill(OF_PROJECT, "text", folder.path())]
        };
        let asked = trusted(all(), data.path(), project).1.unwrap();
        answer(data.path(), project, &asked.key, true).unwrap();
        assert_eq!(trusted(all(), data.path(), project), (all(), None));
        fs::write(&script, "echo two").unwrap();
        let (loaded, asked) = trusted(all(), data.path(), project);
        assert!(loaded.is_empty() && asked.is_some());
    }

    #[test]
    fn a_changed_skill_of_a_project_asks_again() {
        let data = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let project = Path::new("/p");
        let of_user = || skill("user", "u", folder.path());
        let all = |text| vec![skill(OF_PROJECT, text, folder.path()), of_user()];
        let (loaded, asked) = trusted(all("one"), data.path(), project);
        assert_eq!(loaded, [of_user()]);
        let asked = asked.unwrap();
        answer(data.path(), project, &asked.key, true).unwrap();
        assert_eq!(
            trusted(all("one"), data.path(), project),
            (all("one"), None)
        );
        assert!(trusted(all("two"), data.path(), project).1.is_some());
        answer(data.path(), project, &asked.key, false).unwrap();
        assert_eq!(
            trusted(all("one"), data.path(), project),
            (vec![of_user()], None)
        );
    }
}
