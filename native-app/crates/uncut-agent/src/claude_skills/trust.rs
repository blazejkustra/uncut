//! Whether a project's own skills may load. A downloaded project could bring its own, so the user is
//! asked once for each project, and again when one of its skills changed.

use std::path::Path;
use std::{fs, io};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use uncut_compat::json;
use uncut_store::write_atomic;

use super::{ClaudeSkill, OF_PROJECT, files};

const FILE: &str = "claude-skill-trust.json";

/// Skills of a project that wait for the user's yes, and the key to answer with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub key: String,
    pub names: Vec<String>,
}

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Changes with the name of any of the skills, with its text and with every file beside it.
fn key_of<'a>(skills: impl Iterator<Item = &'a ClaudeSkill>) -> String {
    let mut lines: Vec<_> = skills
        .map(|skill| {
            let files = files::digest(&skill.folder);
            format!("{}:{}:{files}", skill.name, hash(&skill.text))
        })
        .collect();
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

/// The skills a session may load, and those it may not because nobody was asked yet.
pub fn trusted(
    all: Vec<ClaudeSkill>,
    data_folder: &Path,
    project: &Path,
) -> (Vec<ClaudeSkill>, Option<Asked>) {
    let of_project = || all.iter().filter(|skill| skill.plugin == OF_PROJECT);
    if of_project().next().is_none() {
        return (all, None);
    }
    let key = key_of(of_project());
    let answers = answers(data_folder);
    let answer = answers
        .get(&*project.to_string_lossy())
        .filter(|answer| answer["key"] == *key);
    match answer.map(|answer| answer["load"] == true) {
        Some(true) => return (all, None),
        Some(false) => return (without_project(all), None),
        None => {}
    }
    let names = of_project().map(|skill| skill.name.clone()).collect();
    (without_project(all), Some(Asked { key, names }))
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

    fn skill(plugin: &str, text: &str) -> ClaudeSkill {
        ClaudeSkill {
            id: "cut".to_string(),
            plugin: plugin.to_string(),
            name: "cut".to_string(),
            description: String::new(),
            folder: "/s".into(),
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
            vec![ClaudeSkill {
                folder: folder.path().into(),
                ..skill(OF_PROJECT, "text")
            }]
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
        let project = Path::new("/p");
        let all = |text| vec![skill(OF_PROJECT, text), skill("user", "u")];
        let (loaded, asked) = trusted(all("one"), data.path(), project);
        assert_eq!(loaded, [skill("user", "u")]);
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
            (vec![skill("user", "u")], None)
        );
    }
}
