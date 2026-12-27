//! The brand kit and the skills a project uses, as `brand.get` answers.

use serde::Deserialize;
use serde_json::{Map, Value};
use uncut_compat::number::to_text;
use uncut_compat::text::{trim, utf16_len};
use uncut_protocol::BrandState;

use crate::js::{head, patterns_in_any_case};

const LONGEST_SKILL: usize = 20_000;
const MOST_POINTS: usize = 12;

patterns_in_any_case! {
    CHECKLIST = r"^[#\s]*(review checklist|checklist|check before handing it over|before handing it over)\b";
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Brand {
    /// As sent. Only their words are needed here.
    kits: Vec<Value>,
    pub skills: Vec<Skill>,
    pub active: Active,
    /// Paths by kit and file name.
    files: Map<String, Value>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Active {
    pub kit: Option<String>,
    pub skills: Vec<String>,
}

/// A skill installed in Uncut.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub body: String,
    /// Of the skills that plugins bring.
    pub plugin: Option<String>,
}

impl Brand {
    pub fn of(state: &BrandState) -> Result<Self, String> {
        let brand = serde_json::to_value(state).and_then(serde_json::from_value);
        brand.map_err(|error| error.to_string())
    }

    pub fn skill_ids(&self) -> Vec<String> {
        self.skills.iter().map(|skill| skill.id.clone()).collect()
    }

    /// The instructions of the skills a message calls.
    pub fn called(&self, ids: &[String]) -> String {
        let called = ids
            .iter()
            .filter_map(|id| self.skills.iter().find(|skill| skill.id == *id));
        let blocks = called.map(|skill| {
            let Skill { id, name, body, .. } = skill;
            let name = name.replace('"', "'");
            let body = head(body, LONGEST_SKILL);
            format!(
                "<skill name=\"{id}\" title=\"{name}\">\nThe user called the skill {id} (/{id}) for this message: follow its instructions.\n{body}\n</skill>"
            )
        });
        blocks.collect::<Vec<_>>().join("\n\n")
    }

    pub fn block(&self) -> String {
        let id_of = |kit: &Value| kit["id"].as_str().map(str::to_string);
        let named = |kits: &[&Value]| {
            let kits = kits.iter().map(|kit| {
                let text = |key: &str| kit[key].as_str().unwrap_or_default();
                format!("\"{}\" ({})", text("name"), text("id"))
            });
            kits.collect::<Vec<_>>().join(", ")
        };
        let kit = self
            .kits
            .iter()
            .find(|kit| self.active.kit.is_some() && id_of(kit) == self.active.kit);
        let mut lines = Vec::new();
        if let Some(kit) = kit {
            lines.extend(self.kit_lines(kit));
            let others: Vec<_> = self
                .kits
                .iter()
                .filter(|other| other["id"] != kit["id"])
                .collect();
            if !others.is_empty() {
                lines.push(format!(
                    "Other kits: {}; brand_read one when the request names its product.",
                    named(&others)
                ));
            }
        } else if self.kits.is_empty() {
            lines.push(
                "No brand kit is chosen for this project. The user has no kits yet.".to_string(),
            );
        } else {
            let kits = named(&self.kits.iter().collect::<Vec<_>>());
            lines.push(format!("No brand kit is chosen for this project. The user's kits: {kits}. A product the request names: its kit (brand_read) if one matches; else ask_user once, don't search the disk or the web for it."));
        }
        let used = self
            .skills
            .iter()
            .filter(|skill| self.active.skills.contains(&skill.id));
        let used: Vec<_> = used
            .map(|skill| format!("{} ({})", skill.name, skill.id))
            .collect();
        if !used.is_empty() {
            lines.push(format!("Skills this project uses: {}. Follow their rules where the user's own direction doesn't decide (skill_read gives one's instructions again); the critic checks their review checklists.", used.join(", ")));
        }
        format!("<brand>\n{}\n</brand>", lines.join("\n"))
    }

    /// The kit of the project in words.
    pub fn kit_text(&self) -> String {
        let active = self.active.kit.as_deref();
        active.map(|id| self.words_of(id)).unwrap_or_default()
    }

    /// Any kit in words. Nothing when there is none with the id.
    pub fn words_of(&self, id: &str) -> String {
        let kit = self.kits.iter().find(|kit| kit["id"] == id);
        kit.map(|kit| self.kit_lines(kit).join("\n"))
            .unwrap_or_default()
    }

    /// The lines of the skills in use that a finished film is checked against, by the skills' names.
    pub fn checklists(&self) -> Vec<(String, Vec<String>)> {
        let used = self.skills.iter();
        let used = used.filter(|skill| self.active.skills.contains(&skill.id));
        used.map(|skill| (skill.name.clone(), checklist(&skill.body)))
            .collect()
    }

    fn kit_lines(&self, kit: &Value) -> Vec<String> {
        let text = |key: &str| kit[key].as_str().unwrap_or_default();
        let whose = if kit["scope"] == "global" {
            "the user's"
        } else {
            "this project's"
        };
        let files = &self.files.get(text("id")).cloned().unwrap_or_default();
        let logo = |key: &str, label: &str| {
            let name = kit["logos"][key].as_str().filter(|name| !name.is_empty())?;
            let path = files[name].as_str().map(|path| format!(" ({path})"));
            Some(format!(
                "{label}: {name}{}",
                path.unwrap_or_else(|| " (missing)".to_string())
            ))
        };
        let colours = list(&kit["colors"]).map(|colour| {
            let name = colour["name"].as_str().filter(|name| !name.is_empty());
            let name = name.map(|name| format!(" ({name})")).unwrap_or_default();
            format!("{} {}{name}", word(&colour["hex"]), word(&colour["role"]))
        });
        let fonts = list(&kit["fonts"]).map(|font| {
            let weight = font["weight"].as_f64().filter(|weight| *weight != 0.0);
            let weight = weight
                .map(|weight| format!(" {}", to_text(weight)))
                .unwrap_or_default();
            let file = font["file"].as_str().filter(|file| !file.is_empty());
            let file = file.map(|file| format!(" (file {file}, loaded everywhere)"));
            let (family, role) = (word(&font["family"]), word(&font["role"]));
            format!("{family} for {role}{weight}{}", file.unwrap_or_default())
        });
        let texts = |key: &str| list(&kit[key]).map(word).collect::<Vec<_>>();
        let lines = [
            Some(format!(
                "Kit \"{}\" ({}, {whose})",
                text("name"),
                text("id")
            )),
            line("What it is", text("about")),
            listed("Colours", colours.collect()),
            listed("Fonts", fonts.collect()),
            logo("light", "Logo on light backgrounds"),
            logo("dark", "Logo on dark backgrounds"),
            logo("mark", "Logo mark"),
            line("Tone", text("tone")),
            listed("Taglines", texts("taglines")),
            listed("URLs", texts("urls")),
            listed("Do", texts("dos")),
            listed("Don't", texts("donts")),
            listed("Examples", texts("examples")),
            kit["style"].as_object().map(|_| style_line(&kit["style"])),
        ];
        lines.into_iter().flatten().collect()
    }
}

/// The points under the heading "Review checklist" of a skill.
fn checklist(body: &str) -> Vec<String> {
    let mut lines = body
        .lines()
        .skip_while(|line| !CHECKLIST.is_match(line))
        .skip(1);
    let point = |line: &str| line.trim().strip_prefix("- ").map(str::to_string);
    let first = lines.find_map(point);
    let rest = lines
        .filter(|line| !line.trim().is_empty())
        .map_while(point);
    let points = first.into_iter().chain(rest);
    points
        .take(MOST_POINTS)
        .map(|line| head(&line, 240))
        .collect()
}

fn style_line(style: &Value) -> String {
    let text = |key: &str| style[key].as_str().unwrap_or_default();
    let source = Some(text("source")).filter(|source| !source.is_empty());
    let source = source
        .map(|source| format!(" (from {source})"))
        .unwrap_or_default();
    let palette = list(&style["palette"]).map(|colour| {
        let role = colour["role"].as_str().filter(|role| !role.is_empty());
        let role = role.map(|role| format!(" {role}")).unwrap_or_default();
        format!("{}{role}", word(&colour["hex"]))
    });
    let parts = [
        Some(format!("Style guide{source}:")),
        listed(" palette", palette.collect()),
        line(" type", text("type")),
        line(" shot lengths", text("shotLengths")),
        line(" transitions", text("transitions")),
        line(" camera", text("camera")),
        line(" grain", text("grain")),
        line(" notes", text("notes")),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(";")
}

/// None without words.
pub(super) fn line(label: &str, text: &str) -> Option<String> {
    let text = trim(text);
    (utf16_len(text) > 0).then(|| format!("{label}: {text}"))
}

pub(super) fn listed(label: &str, texts: Vec<String>) -> Option<String> {
    let texts: Vec<_> = texts.into_iter().filter(|text| !text.is_empty()).collect();
    (!texts.is_empty()).then(|| format!("{label}: {}", texts.join("; ")))
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn word(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}
