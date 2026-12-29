//! `project_check`: the taste rules over the project, with what the plugins found.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};
use uncut_agent::hosts::{self as told, ChecksAsked, Edit};
use uncut_checks::{
    BrandPalette, Evidence, GraphicFonts, Machine, PluginRule, Request, RuleSet, SoundProfile,
    StandIn, disabled_rules, place_theme_fonts, run, sound_sheet,
};
use uncut_compat::json::number;
use uncut_compat::number::{parse, round, to_fixed};
use uncut_engine::Inspector;
use uncut_model::{Id, ItemType, Project};
use uncut_protocol::PluginChecks;
use uncut_protocol::agent::IntendedFinding;
use uncut_scene::has_emoji;

use super::Bench;

/// A finding of it is drawn wrong, whatever the taste.
const ERRORS: &str = "font-missing";
/// Seconds that the user's mark may be off.
const SLACK: f64 = 1.0;
const FIX_ERRORS: &str = "Fix every error first: it is drawn wrong as it is (a missing font falls back to another one). Then fix each warning (a fix's ops go into timeline_edit as they are, with your baseRevision) or tell the user why it's right as it is. Info notes are suggestions.";
const FIX_WARNINGS: &str = "Fix each warning (a fix's ops go into timeline_edit as they are, with your baseRevision) or tell the user why it's right as it is. Info notes are suggestions. Checks never block the export.";
const NOTHING: &str = "Nothing to fix.";

/// Of the allowed plugins.
pub struct FromPlugins {
    pub rules: Vec<PluginRule>,
    /// What their own programs found.
    pub found: PluginChecks,
}

/// What the project is checked with besides itself.
pub struct Known {
    pub plugins: FromPlugins,
    pub brand: Option<BrandPalette>,
}

pub fn check(bench: &mut Bench, edit: &Edit, asked: &ChecksAsked, known: Known) -> Value {
    let Known { plugins, brand } = known;
    let project = &edit.project;
    let looked = Looked::at(bench, edit, brand);
    let sound = SoundProfile::parse(asked.sound).unwrap_or_default();
    let request = Request {
        rules: RuleSet::Agent,
        sound,
        without: &[],
        plugins: &plugins.rules,
    };
    let mut own = run(project, &looked, request).checks;
    place_theme_fonts(project, &mut own);
    let disabled = disabled_rules(project);
    let of_plugins = plugins.found.checks.into_iter();
    let of_plugins = of_plugins.filter(|check| !disabled.iter().any(|id| check["id"] == **id));
    let all: Vec<_> = own
        .iter()
        .map(|check| check.to_value())
        .chain(of_plugins)
        .collect();
    let answer = Report {
        edit,
        asked,
        disabled,
        sound,
        notes: plugins.found.notes,
    };
    answer.told(all)
}

/// What the critic is told: the findings as they are, and the sound in words.
pub fn evidence(
    bench: &mut Bench,
    edit: &Edit,
    sound: &str,
    brand: Option<BrandPalette>,
) -> told::Evidence {
    let project = &edit.project;
    let looked = Looked::at(bench, edit, brand);
    let sound = SoundProfile::parse(sound).unwrap_or_default();
    let request = Request {
        rules: RuleSet::Agent,
        sound,
        without: &[],
        plugins: &[],
    };
    let findings = run(project, &looked, request).checks;
    told::Evidence {
        findings: findings.iter().map(|check| check.to_value()).collect(),
        sound: sound_sheet(project, None, sound),
    }
}

struct Report<'a> {
    edit: &'a Edit,
    asked: &'a ChecksAsked,
    disabled: &'a [String],
    sound: SoundProfile,
    notes: Vec<String>,
}

fn is_error(check: &Value) -> bool {
    check["id"] == ERRORS && check["severity"] == "warn"
}

fn rank(check: &Value) -> u8 {
    match (is_error(check), check["severity"] == "warn") {
        (true, _) => 0,
        (_, true) => 1,
        _ => 2,
    }
}

impl Report<'_> {
    fn told(self, mut all: Vec<Value>) -> Value {
        let fps = self.edit.project.canvas.fps;
        let before = all.len();
        all.retain(|check| !self.is_intended(check, fps));
        let intended = before - all.len();
        let frame = |check: &Value| check["frame"].as_f64().unwrap_or(f64::INFINITY);
        all.sort_by(|a, b| rank(a).cmp(&rank(b)).then(frame(a).total_cmp(&frame(b))));
        all.retain(|check| self.is_asked(check));
        let errors = all.iter().filter(|check| is_error(check)).count();
        let warnings = all
            .iter()
            .filter(|check| check["severity"] == "warn")
            .count()
            - errors;
        let mut told = json!({ "revision": self.edit.revision });
        if errors > 0 {
            told["errors"] = errors.into();
        }
        told["warnings"] = warnings.into();
        told["notes"] = (all.len() - warnings - errors).into();
        told["checks"] = all.iter().map(|check| row(check, fps)).collect();
        if !self.disabled.is_empty() {
            told["disabled"] = self.disabled.into();
        }
        told["soundProfile"] = self.sound.describe().into();
        if intended > 0 {
            let plural = if intended == 1 { "" } else { "s" };
            told["intended"] =
                format!("{intended} sound finding{plural} the user marked Intended left out")
                    .into();
        }
        if !self.notes.is_empty() {
            told["pluginNotes"] = self.notes.into();
        }
        told["note"] = match (errors, all.len()) {
            (0, 0) => NOTHING,
            (0, _) => FIX_WARNINGS,
            _ => FIX_ERRORS,
        }
        .into();
        told
    }

    fn is_asked(&self, check: &Value) -> bool {
        let ChecksAsked {
            rules, severity, ..
        } = self.asked;
        let is_rule = rules.is_empty() || rules.iter().any(|rule| check["id"] == **rule);
        is_rule
            && severity
                .as_ref()
                .is_none_or(|severity| check["severity"] == **severity)
    }

    /// A finding about the sound that the user wants to stay as it is.
    fn is_intended(&self, check: &Value, fps: f64) -> bool {
        if check["id"] != "sound" {
            return false;
        }
        let key = check["key"].as_str().unwrap_or_default();
        let kind: Vec<_> = key.split(':').take(2).collect();
        let kind = kind.join(":");
        let seconds = |frame: &Value| Some(round(frame.as_f64()? / fps * 100.0) / 100.0);
        let from = seconds(&check["frame"]);
        let to = seconds(&check["range"]["end"]);
        let is_there = |marked: &IntendedFinding| match (from, marked.from) {
            (Some(from), Some(marked_from)) => {
                let end = to.map_or(from, |to| to.max(from));
                let marked_to = marked.to.unwrap_or(marked_from);
                end >= marked_from - SLACK && from <= marked_to + SLACK
            }
            (from, marked_from) => from.is_none() && marked_from.is_none(),
        };
        let mut marked = self.asked.intended.iter();
        marked.any(|marked| marked.kind == kind && is_there(marked))
    }
}

/// A finding as the agent reads it.
fn row(check: &Value, fps: f64) -> Value {
    let severity = match is_error(check) {
        true => "error".into(),
        false => check["severity"].clone(),
    };
    let mut row = Map::new();
    row.insert("rule".into(), check["id"].clone());
    row.insert("severity".into(), severity);
    row.insert("message".into(), check["message"].clone());
    let mut keep = |from: &str, to: &str| {
        let value = check.get(from).filter(|value| !value.is_null());
        let value = value.filter(|value| value.as_array().is_none_or(|list| !list.is_empty()));
        if let Some(value) = value {
            row.insert(to.to_owned(), value.clone());
        }
    };
    keep("itemIds", "items");
    keep("frame", "frame");
    if let Some(frame) = check["frame"].as_f64() {
        let seconds = parse(&to_fixed(frame / fps, 2));
        row.insert("seconds".into(), number(seconds));
    }
    for (key, value) in ["range", "fix", "hint"].map(|key| (key, check.get(key))) {
        if let Some(value) = value.filter(|value| !value.is_null()) {
            row.insert(key.to_owned(), value.clone());
        }
    }
    Value::Object(row)
}

struct Looked<'a> {
    project: &'a Project,
    inspector: &'a Inspector,
    has_emoji_font: bool,
    /// The fonts that graphics ask for, by their files. One that can't be drawn isn't there.
    graphics: HashMap<String, GraphicFonts>,
    brand: Option<BrandPalette>,
}

impl<'a> Looked<'a> {
    fn at(bench: &'a mut Bench, edit: &'a Edit, brand: Option<BrandPalette>) -> Self {
        let project = &edit.project;
        let inspector = bench.inspector(edit);
        let mut graphics = HashMap::new();
        let items = project.tracks.iter().flat_map(|track| &track.items);
        for item in items.filter(|item| item.item_type == ItemType::Graphic) {
            let source = item.src.clone().unwrap_or_default();
            if graphics.contains_key(&source) {
                continue;
            }
            if let Ok(study) = inspector.study(project, item) {
                let fonts = GraphicFonts {
                    asked: study.fonts,
                    own: Vec::new(),
                };
                graphics.insert(source, fonts);
            }
        }
        Self {
            project,
            has_emoji_font: inspector.has_emoji_font(),
            inspector,
            graphics,
            brand,
        }
    }
}

impl Evidence for Looked<'_> {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        None
    }

    fn brand(&self) -> Option<Option<&BrandPalette>> {
        Some(self.brand.as_ref())
    }

    fn has_font(&self, family: &str) -> Option<bool> {
        Some(self.inspector.has_font(family))
    }

    fn lacks_emoji(&self, words: &str) -> bool {
        has_emoji(words) && !self.has_emoji_font
    }

    fn stand_ins(&self, font: Option<&str>, words: &str) -> Vec<StandIn> {
        let found = self.inspector.stand_ins(self.project, font, words);
        let found = found.into_iter().map(|it| StandIn {
            lacking: it.lacking,
            family: it.family,
            letters: it.letters,
        });
        found.collect()
    }

    fn machine(&self) -> Option<Machine> {
        let is_mac = cfg!(target_os = "macos");
        Some(Machine {
            name: match is_mac {
                true => "this Mac",
                false => "the computer that Uncut runs on",
            },
            has_system_fonts: is_mac || self.inspector.has_font("SF Pro Display"),
        })
    }

    fn graphic_fonts(&self, src: &str) -> Option<GraphicFonts> {
        self.graphics.get(src).cloned()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use uncut_model::{JsonField, Project};

    use super::*;

    fn told(checks: Value, asked: &ChecksAsked) -> Value {
        let project = json!({
            "format": "uncut/0",
            "name": "P",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [],
            "tracks": [],
        });
        let edit = Edit {
            folder: "/p".into(),
            revision: 4,
            project: Arc::new(Project::from_value(project).unwrap()),
        };
        let report = Report {
            edit: &edit,
            asked,
            disabled: &[],
            sound: SoundProfile::Strict,
            notes: Vec::new(),
        };
        report.told(checks.as_array().cloned().unwrap())
    }

    fn finding(id: &str, severity: &str, frame: i64) -> Value {
        json!({ "id": id, "key": format!("{id}:a:b"), "severity": severity, "message": "M", "frame": frame })
    }

    #[test]
    fn errors_come_first_then_warnings_by_time() {
        let checks = json!([
            finding("pace", "info", 1),
            finding("pace", "warn", 50),
            finding("text", "warn", 10),
            finding(ERRORS, "warn", 90),
        ]);
        let told = told(checks, &ChecksAsked::default());
        let counts = [&told["errors"], &told["warnings"], &told["notes"]];
        assert_eq!(counts, [&json!(1), &json!(2), &json!(1)]);
        let rows = told["checks"].as_array().unwrap();
        let order: Vec<_> = rows.iter().map(|row| row["frame"].as_i64()).collect();
        assert_eq!(order, [Some(90), Some(10), Some(50), Some(1)]);
        assert_eq!(rows[0]["severity"], "error");
        assert_eq!(rows[1]["seconds"], 0.33);
        assert_eq!(told["note"], FIX_ERRORS);
    }

    #[test]
    fn a_filter_and_a_mark_leave_findings_out() {
        let checks = json!([finding("sound", "warn", 30), finding("text", "info", 0)]);
        let marked = |from: f64| IntendedFinding {
            kind: "sound:a".into(),
            what: String::new(),
            from: Some(from),
            to: None,
            at: String::new(),
        };
        let with = |from| ChecksAsked {
            severity: Some("warn".into()),
            intended: vec![marked(from)],
            ..ChecksAsked::default()
        };
        let near = told(checks.clone(), &with(2.0));
        assert_eq!(
            near["intended"],
            "1 sound finding the user marked Intended left out"
        );
        assert_eq!(
            (&near["checks"], &near["note"]),
            (&json!([]), &json!(NOTHING))
        );
        let far = told(checks, &with(2.1));
        assert_eq!(far["checks"].as_array().unwrap().len(), 1);
        assert!(far.get("intended").is_none());
    }
}
