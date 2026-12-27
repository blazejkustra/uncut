//! Kits and skills on the disk: `brand/kits/<id>/kit.json` with its files and
//! `brand/skills/<id>.json`, in the app's data folder and in a project, whose own win. What a
//! project uses stands in its `brand/active.json`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use uncut_compat::collation::compare;
use uncut_compat::json;
use uncut_compat::text::slug;
use uncut_plugins::Skill;
use uncut_protocol::{BrandActive, BrandKit, BrandScope, BrandSkill, BrandState};
use uncut_store::{folder_in_project, iso_now, place_in_project, write_atomic, write_in_project};

use super::shape::{self, FILE_ENDINGS, ending_of, is_file_name, is_font, is_id};
use super::used;
use crate::whole_files::copy_new;

const MB: u64 = 1024 * 1024;
const LARGEST_FILE: u64 = 200 * MB;
const LARGEST_FONT: u64 = 2 * MB;
const MOST_ACTIVE: usize = 20;
const NOT_A_PROJECT: &str = "Open a project first.";

type Files = BTreeMap<String, String>;

/// Its problems are sentences for the user.
pub(crate) struct Shelf {
    pub data_folder: PathBuf,
    pub project: Option<PathBuf>,
    /// Of the plugins that the user allowed.
    pub plugin_skills: Vec<Skill>,
}

fn said(error: io::Error) -> String {
    error.to_string()
}

/// A folder or file itself. What a link leads to doesn't count.
fn names_in(folder: &Path, wanted: impl Fn(&fs::FileType) -> bool) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let entries = entries.filter(|entry| entry.file_type().is_ok_and(|kind| wanted(&kind)));
    let mut names: Vec<_> = entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    names
}

fn read_json(file: &Path) -> Option<Value> {
    json::parse(&fs::read_to_string(file).ok()?).ok()
}

fn pretty(value: &impl Serialize) -> String {
    let value = serde_json::to_value(value).unwrap_or_default();
    json::stringify_pretty(&value, 2) + "\n"
}

fn files_of(folder: &Path) -> Files {
    let names = names_in(folder, fs::FileType::is_file).into_iter();
    let names = names.filter(|name| name != "kit.json" && is_file_name(name));
    let files = names.map(|name| {
        let path = folder.join(&name).display().to_string();
        (name, path)
    });
    files.collect()
}

pub(super) fn of_plugin(skill: &Skill) -> BrandSkill {
    BrandSkill {
        id: skill.name.clone(),
        name: skill.title.clone(),
        description: skill.description.clone(),
        body: skill.instructions.clone(),
        plugin: Some(skill.plugin.clone()),
        plugin_name: Some(skill.plugin_name.clone()),
        builtin: skill.is_of_uncut.then_some(true),
        ..BrandSkill::default()
    }
}

impl Shelf {
    fn base(&self, scope: BrandScope) -> Result<PathBuf, String> {
        match (scope, &self.project) {
            (BrandScope::Global, _) => Ok(self.data_folder.join("brand")),
            (BrandScope::Project, Some(project)) => Ok(project.join("brand")),
            (BrandScope::Project, None) => Err(NOT_A_PROJECT.into()),
        }
    }

    fn write(&self, scope: BrandScope, name: &str, text: &str) -> Result<(), String> {
        let file = self.base(scope)?.join(name);
        let written = match (scope, &self.project) {
            (BrandScope::Project, Some(project)) => write_in_project(project, &file, text),
            _ => file
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| write_atomic(&file, text)),
        };
        written.map_err(said)
    }

    fn folder(&self, scope: BrandScope, name: &str) -> Result<PathBuf, String> {
        let folder = self.base(scope)?.join(name);
        match (scope, &self.project) {
            (BrandScope::Project, Some(project)) => {
                folder_in_project(project, &folder).map_err(said)
            }
            _ => fs::create_dir_all(&folder).map(|()| folder).map_err(said),
        }
    }

    fn remove(&self, scope: BrandScope, name: &str) -> Result<(), String> {
        let mut path = self.base(scope)?.join(name);
        if let (BrandScope::Project, Some(project)) = (scope, &self.project) {
            path = place_in_project(project, &path).map_err(said)?;
        }
        let removed = match path.symlink_metadata() {
            Ok(about) if about.is_dir() => fs::remove_dir_all(&path),
            Ok(_) => fs::remove_file(&path),
            Err(_) => return Ok(()),
        };
        removed.map_err(said)
    }

    fn kits_in(&self, scope: BrandScope) -> Vec<(BrandKit, Files)> {
        let Ok(kits) = self.base(scope).map(|base| base.join("kits")) else {
            return Vec::new();
        };
        let ids = names_in(&kits, fs::FileType::is_dir).into_iter();
        let kits = ids.filter(|id| is_id(id)).filter_map(|id| {
            let folder = kits.join(&id);
            let raw = read_json(&folder.join("kit.json"))?;
            Some((shape::kit(&raw, scope, &id)?, files_of(&folder)))
        });
        kits.collect()
    }

    fn skills_in(&self, scope: BrandScope) -> Vec<BrandSkill> {
        let Ok(skills) = self.base(scope).map(|base| base.join("skills")) else {
            return Vec::new();
        };
        let names = names_in(&skills, fs::FileType::is_file).into_iter();
        let skills = names.filter_map(|name| {
            let id = name.strip_suffix(".json").filter(|id| is_id(id))?;
            shape::skill(&read_json(&skills.join(&name))?, scope, id)
        });
        skills.collect()
    }

    fn is_of_plugin(&self, id: &str) -> bool {
        self.plugin_skills.iter().any(|skill| skill.name == id)
    }

    /// What the project says it uses, whether it is here or not.
    fn chosen(&self) -> BrandActive {
        let project = self.project.as_ref();
        let raw = project.and_then(|project| read_json(&project.join("brand/active.json")));
        let raw = raw.unwrap_or_default();
        let kit = raw["kit"].as_str().filter(|id| is_id(id));
        let skills = raw["skills"].as_array().into_iter().flatten();
        let skills = skills.filter_map(Value::as_str).filter(|id| is_id(id));
        BrandActive {
            kit: kit.map(str::to_string),
            skills: skills.take(MOST_ACTIVE).map(str::to_string).collect(),
        }
    }

    pub fn state(&self) -> BrandState {
        let mut kits: BTreeMap<String, (BrandKit, Files)> = BTreeMap::new();
        let mut skills: BTreeMap<String, BrandSkill> = BTreeMap::new();
        for scope in [BrandScope::Global, BrandScope::Project] {
            let found = self.kits_in(scope).into_iter();
            kits.extend(found.map(|found| (found.0.id.clone(), found)));
            let found = self.skills_in(scope).into_iter();
            skills.extend(found.map(|skill| (skill.id.clone(), skill)));
        }
        let of_plugins = self.plugin_skills.iter().map(of_plugin);
        skills.extend(of_plugins.map(|skill| (skill.id.clone(), skill)));
        let chosen = self.chosen();
        let active = BrandActive {
            kit: chosen.kit.filter(|id| kits.contains_key(id)),
            skills: chosen
                .skills
                .into_iter()
                .filter(|id| skills.contains_key(id))
                .collect(),
        };
        let files = kits
            .iter()
            .map(|(id, (_, files))| (id.clone(), files.clone()));
        let files = files.collect();
        let mut kits: Vec<_> = kits.into_values().map(|(kit, _)| kit).collect();
        kits.sort_by(|a, b| compare(&a.name, &b.name));
        let mut skills: Vec<_> = skills.into_values().collect();
        skills.sort_by(|a, b| compare(&a.name, &b.name));
        BrandState {
            kits,
            skills,
            active,
            files,
            ..BrandState::default()
        }
    }

    /// The project gets the logos and fonts of its kit, so that it draws the same without the kit.
    pub fn bring_to_project(&self, state: &BrandState) {
        let Some(project) = &self.project else { return };
        let brought = match (state.active_kit(), self.chosen().kit) {
            (Some(kit), _) => used::keep(project, kit, state.files.get(&kit.id)),
            (None, None) => used::forget(project),
            (None, Some(_)) => Ok(()),
        };
        if let Err(error) = brought {
            tracing::warn!("the kit's logos and fonts aren't in the project: {error}");
        }
    }

    pub fn save_kit(&self, kit: &BrandKit) -> Result<BrandKit, String> {
        let id = match is_id(&kit.id) {
            true => kit.id.clone(),
            false => slug(&kit.name, "kit"),
        };
        let raw = serde_json::to_value(kit).unwrap_or_default();
        let mut kit = shape::kit(&raw, kit.scope, &id).ok_or("That kit isn't valid.")?;
        kit.updated_at = Some(iso_now());
        let mut stored = json!(kit);
        if let Some(fields) = stored.as_object_mut() {
            fields.shift_remove("scope");
        }
        self.write(kit.scope, &format!("kits/{id}/kit.json"), &pretty(&stored))?;
        Ok(kit)
    }

    pub fn delete_kit(&self, id: &str, scope: BrandScope) -> Result<(), String> {
        if !is_id(id) {
            return Err("No such kit.".into());
        }
        self.remove(scope, &format!("kits/{id}"))?;
        let is_used = self.chosen().kit.as_deref() == Some(id);
        let is_gone = !self.state().kits.iter().any(|kit| kit.id == id);
        if is_used && is_gone {
            self.choose(&BrandActive {
                kit: None,
                ..self.chosen()
            })?;
        }
        Ok(())
    }

    fn free_skill_id(&self, name: &str) -> String {
        let taken: Vec<_> = self.state().skills.into_iter().map(|it| it.id).collect();
        let stem = slug(name, "skill");
        let numbered = (2..).map(|number| format!("{stem}-{number}"));
        let mut ids = [stem.clone()].into_iter().chain(numbered);
        ids.find(|id| !taken.contains(id)).unwrap_or(stem)
    }

    pub fn save_skill(&self, skill: &BrandSkill) -> Result<(), String> {
        let id = match is_id(&skill.id) {
            true => skill.id.clone(),
            false => self.free_skill_id(&skill.name),
        };
        if skill.builtin.is_some() || skill.plugin.is_some() || self.is_of_plugin(&id) {
            return Err(
                "A plugin's skills can't be changed: duplicate it and edit the copy.".into(),
            );
        }
        let raw = serde_json::to_value(skill).unwrap_or_default();
        let mut skill = shape::skill(&raw, skill.scope, &id).ok_or("That skill isn't valid.")?;
        skill.updated_at = Some(iso_now());
        let mut stored = json!(skill);
        if let Some(fields) = stored.as_object_mut() {
            fields.shift_remove("scope");
        }
        self.write(skill.scope, &format!("skills/{id}.json"), &pretty(&stored))
    }

    pub fn delete_skill(&self, id: &str, scope: BrandScope) -> Result<(), String> {
        if !is_id(id) {
            return Err("No such skill.".into());
        }
        if self.is_of_plugin(id) {
            return Err(
                "A plugin's skills can't be deleted here. Remove the plugin in Settings, Plugins."
                    .into(),
            );
        }
        self.remove(scope, &format!("skills/{id}.json"))
    }

    pub fn choose(&self, active: &BrandActive) -> Result<(), String> {
        let mut skills: Vec<&String> = Vec::new();
        for id in active.skills.iter().filter(|id| is_id(id)) {
            if !skills.contains(&id) && skills.len() < MOST_ACTIVE {
                skills.push(id);
            }
        }
        let kit = active.kit.as_ref().filter(|id| is_id(id));
        let chosen = json!({ "kit": kit, "skills": skills });
        self.write(BrandScope::Project, "active.json", &pretty(&chosen))
    }

    /// Copies a file into a kit's folder under a name that is free there.
    pub fn add_file(&self, kit: &str, scope: BrandScope, path: &Path) -> Result<String, String> {
        if !is_id(kit) {
            return Err("No such kit.".into());
        }
        let shown = path.file_name().unwrap_or_default().to_string_lossy();
        let ending = ending_of(&shown);
        if ["woff", "woff2"].contains(&&*ending) {
            return Err(format!(
                "{shown} is a web font, which Uncut can't read. Take the family's TTF or OTF file."
            ));
        }
        if !FILE_ENDINGS.contains(&&*ending) {
            return Err(format!(
                "{shown} can't go in a kit. It keeps pictures, fonts and short clips ({}).",
                FILE_ENDINGS.join(", ")
            ));
        }
        let about = fs::metadata(path).ok().filter(fs::Metadata::is_file);
        let about = about.ok_or_else(|| format!("{shown} isn't a file."))?;
        let most = if is_font(&shown) {
            LARGEST_FONT
        } else {
            LARGEST_FILE
        };
        if about.len() > most {
            return Err(format!("{shown} is over {} MB.", most / MB));
        }
        let folder = self.folder(scope, &format!("kits/{kit}"))?;
        let stem = stem_of(path);
        for number in 1..1000 {
            let name = match number {
                1 => format!("{stem}.{ending}"),
                number => format!("{stem}-{number}.{ending}"),
            };
            if copy_new(path, &folder, &name).map_err(said)? {
                return Ok(name);
            }
        }
        Err(format!("The kit has too many files called {stem}."))
    }
}

fn stem_of(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut safe = String::new();
    for letter in stem.chars() {
        if letter.is_ascii_alphanumeric() || "._ -".contains(letter) {
            safe.push(letter);
        } else if !safe.ends_with('-') {
            safe.push('-');
        }
    }
    let is_first = |letter: char| letter.is_ascii_alphanumeric();
    let safe = safe.trim_start_matches(|letter| !is_first(letter));
    let safe: String = safe.chars().take(80).collect();
    if safe.is_empty() { "file".into() } else { safe }
}
