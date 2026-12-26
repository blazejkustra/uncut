//! What a plugin adds as data: text looks, components, check rules, colour looks, shader effects
//! and skills.

use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};
use uncut_compat::json::{self, Object};
use uncut_model::schema::Schema;
use uncut_model::shader::shader_problems;
use uncut_protocol::{
    ContributedComponent, ContributedFilter, ContributedShader, Contributes, PluginContributions,
};

use crate::icon::plain;
use crate::manifest::{Manifest, describe, text};

/// A scene script of a component is refused above this size, like the template it takes the place of.
pub const MOST_SCENE_BYTES: u64 = 64 * 1024;

/// Uncut's own skills, whose names no other plugin may take.
const OWN_SKILLS: [&str; 15] = [
    "launch-promo",
    "product-demo",
    "talking-head",
    "social-cutdown",
    "explainer",
    "title-sequence",
    "motion-craft",
    "sound-design",
    "brand-application",
    "make-brand-kit",
    "loudness-rules",
    "echo-cleanup",
    "broll-over-dialogue",
    "cut-takes",
    "motion-film",
];

static SCRIPTY: LazyLock<Regex> = LazyLock::new(|| {
    compiled(
        r"(?i)<\s*script|\bon[a-z]+\s*=|<\s*/?\s*(iframe|object|embed|base|meta|link|form|frame|frameset|portal)\b",
    )
});
static SCRIPT_ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| compiled(r"(?i)(javascript|vbscript|livescript):|data:text/html"));

fn compiled(pattern: &str) -> Regex {
    Regex::new(pattern).expect("the pattern is a constant")
}

/// The names that plugins can't take.
#[derive(Clone, Debug, Default)]
pub struct Reserved {
    /// The ids of the built-in modules.
    pub modules: HashSet<String>,
    /// Whether the agent has a tool of its own with a name.
    pub is_tool: Option<fn(&str) -> bool>,
}

impl Reserved {
    pub fn has_tool(&self, name: &str) -> bool {
        self.is_tool.is_some_and(|is_tool| is_tool(name))
    }

    fn has_move(&self, id: &str) -> bool {
        id.starts_with("move.") && self.modules.contains(id)
    }

    fn has_look(&self, id: &str) -> bool {
        id.starts_with("text.") && self.modules.contains(id)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Component {
    pub shown: ContributedComponent,
    /// Its scene script.
    pub scene: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub id: String,
    pub title: String,
    pub description: String,
    pub severity: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// `{"type": "max-words", "max": 8}` for example.
    pub rule: Value,
    pub plugin: String,
    pub plugin_name: String,
}

impl Rule {
    /// The plugin's program checks it.
    pub fn is_of_program(&self) -> bool {
        self.rule.get("type").and_then(Value::as_str) == Some("process")
    }
}

/// Instructions that the agent follows when they fit, or when the user writes `/name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skill {
    pub name: String,
    pub title: String,
    pub description: String,
    pub instructions: String,
    pub plugin: String,
    pub plugin_name: String,
    pub is_of_uncut: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Contributions {
    /// With `id`, `name`, `description`, `plugin` and `pluginName`.
    pub looks: Vec<Value>,
    pub components: Vec<Component>,
    pub rules: Vec<Rule>,
    pub filters: Vec<ContributedFilter>,
    pub shaders: Vec<ContributedShader>,
    pub skills: Vec<Skill>,
}

/// Reads the entries of a manifest that passed its checks. Each one left out gives a warning.
/// `scene` finds the script of a component by its id.
pub fn read_contributions(
    manifest: &Manifest,
    reserved: &Reserved,
    is_bundled: bool,
    scene: impl Fn(&str) -> Option<String>,
) -> (Contributions, Vec<String>) {
    let mut reader = Reader {
        manifest,
        reserved,
        is_bundled,
        taken: HashSet::new(),
        warnings: Vec::new(),
    };
    let contributions = Contributions {
        looks: reader.looks(),
        components: reader.components(scene),
        rules: reader.rules(),
        filters: reader.filters(),
        shaders: reader.shaders(),
        skills: reader.skills(),
    };
    (contributions, reader.warnings)
}

struct Reader<'a> {
    manifest: &'a Manifest,
    reserved: &'a Reserved,
    is_bundled: bool,
    taken: HashSet<String>,
    warnings: Vec<String>,
}

impl Reader<'_> {
    fn entries(&self, kind: &str) -> Vec<Value> {
        let entries = self.manifest.all.get("contributes");
        let entries = entries.and_then(|all| all.get(kind)?.as_array());
        entries.cloned().unwrap_or_default()
    }

    fn leave_out(&mut self, what: &str, id: &str, why: impl std::fmt::Display) {
        self.warnings
            .push(format!("Its {what} {id} is left out: {why}."));
    }

    /// An id belongs to one plugin: that plugin's id, a dot and one name.
    fn accept(&mut self, what: &str, id: &str) -> bool {
        let own = &self.manifest.id;
        let name = id.strip_prefix(own.as_str());
        let name = name.and_then(|rest| rest.strip_prefix('.'));
        if name.is_none_or(|name| name.contains('.')) {
            let why = format!("its id must be the plugin's id, {own}, a dot and one name");
            self.leave_out(what, id, why);
            return false;
        }
        if self.reserved.modules.contains(id) {
            self.leave_out(what, id, "a built-in has that id");
            return false;
        }
        if !self.taken.insert(id.to_string()) {
            self.leave_out(what, id, "another plugin (or entry) has that id");
            return false;
        }
        true
    }

    fn looks(&mut self) -> Vec<Value> {
        let entries = self.entries("looks");
        let own: HashSet<_> = entries.iter().filter_map(|look| text(look, "id")).collect();
        let kept = entries.iter().filter_map(|entry| self.look(entry, &own));
        kept.collect()
    }

    fn look(&mut self, entry: &Value, own: &HashSet<String>) -> Option<Value> {
        let id = text(entry, "id")?;
        let look = entry.get("look")?.as_object()?;
        let moves = look.get("animation").and_then(Value::as_object);
        let moves = moves.into_iter().flat_map(Object::values);
        let unknown = moves.map(|step| text(step, "module")).find(|step| {
            !step
                .as_ref()
                .is_some_and(|step| self.reserved.has_move(step))
        });
        if let Some(step) = unknown {
            let step = step.unwrap_or_else(|| "(none)".to_string());
            let why = format!("its move {step} isn't one of Uncut's moves");
            self.leave_out("look", &id, why);
            return None;
        }
        let others = look.get("with").and_then(Value::as_array);
        let others = others.into_iter().flatten();
        let unknown = others
            .filter_map(|other| text(other, "look"))
            .find(|other| !self.reserved.has_look(other) && !own.contains(other));
        if let Some(other) = unknown {
            let why =
                format!("it comes with {other}, which isn't a built-in look or one of its own");
            self.leave_out("look", &id, why);
            return None;
        }
        if !self.accept("look", &id) {
            return None;
        }
        let name = text(entry, "name").unwrap_or_default();
        let mut whole = object(json!({
            "font": "sans", "tracking": 0, "lineHeight": 1.1, "color": "fg", "text": name
        }));
        for (key, value) in look {
            json::insert(&mut whole, key, value.clone());
        }
        let about = object(json!({
            "id": id, "name": name, "description": described(entry),
            "plugin": self.manifest.id, "pluginName": self.manifest.name
        }));
        for (key, value) in about {
            json::insert(&mut whole, &key, value);
        }
        Some(whole.into())
    }

    fn components(&mut self, scene: impl Fn(&str) -> Option<String>) -> Vec<Component> {
        let entries = self.entries("components");
        let kept = entries.iter().filter_map(|entry| {
            let id = text(entry, "id")?;
            if let Some(why) = component_problem(entry) {
                self.leave_out("component", &id, why);
                return None;
            }
            let Some(scene) = scene(&id) else {
                let why = format!(
                    "it has no scene script. This Uncut draws components from a script: put \
                     {id}.js beside the manifest"
                );
                self.leave_out("component", &id, why);
                return None;
            };
            if !self.accept("component", &id) {
                return None;
            }
            let params = entry.get("params").cloned();
            let params = params.unwrap_or_else(|| json!({ "type": "object", "properties": {} }));
            Some(Component {
                shown: ContributedComponent {
                    id,
                    name: text(entry, "name").unwrap_or_default(),
                    description: described(entry),
                    plugin: self.manifest.id.clone(),
                    plugin_name: self.manifest.name.clone(),
                    defaults: defaults_of(&params),
                    params,
                },
                scene,
            })
        });
        kept.collect()
    }

    fn rules(&mut self) -> Vec<Rule> {
        let entries = self.entries("rules");
        let kept = entries.iter().filter_map(|entry| {
            let rule = Rule {
                id: text(entry, "id")?,
                title: text(entry, "title")?,
                description: described(entry),
                severity: text(entry, "severity").unwrap_or_else(|| "warn".to_string()),
                hint: text(entry, "hint").filter(|hint| !hint.is_empty()),
                rule: entry.get("rule")?.clone(),
                plugin: self.manifest.id.clone(),
                plugin_name: self.manifest.name.clone(),
            };
            if rule.is_of_program() && self.manifest.program.is_none() {
                let why = "a \"process\" rule needs a plugin that runs a program";
                self.leave_out("check", &rule.id, why);
                return None;
            }
            self.accept("check", &rule.id).then_some(rule)
        });
        kept.collect()
    }

    fn filters(&mut self) -> Vec<ContributedFilter> {
        let entries = self.entries("filters");
        let kept = entries.iter().filter_map(|entry| {
            let id = text(entry, "id")?;
            self.accept("filter", &id).then(|| ContributedFilter {
                id,
                name: text(entry, "name").unwrap_or_default(),
                description: described(entry),
                plugin: self.manifest.id.clone(),
                plugin_name: self.manifest.name.clone(),
                look: entry.get("look").cloned().unwrap_or_default(),
            })
        });
        kept.collect()
    }

    fn shaders(&mut self) -> Vec<ContributedShader> {
        let entries = self.entries("shaders");
        let kept = entries.iter().filter_map(|entry| {
            let id = text(entry, "id")?;
            let params = entry.get("params").and_then(Value::as_array);
            let params = params.cloned().unwrap_or_default();
            let wgsl = text(entry, "wgsl").unwrap_or_default();
            let problems = shader_problems(&params, &wgsl);
            if let Some(first) = problems.first() {
                let first = first.strip_suffix('.').unwrap_or(first);
                let more = match problems.len() {
                    1 => String::new(),
                    all => format!(" (and {} more)", all - 1),
                };
                self.leave_out("shader effect", &id, format!("{first}{more}"));
                return None;
            }
            self.accept("shader effect", &id)
                .then(|| ContributedShader {
                    id,
                    name: text(entry, "name").unwrap_or_default(),
                    description: described(entry),
                    plugin: self.manifest.id.clone(),
                    plugin_name: self.manifest.name.clone(),
                    params,
                    wgsl,
                })
        });
        kept.collect()
    }

    /// The user types their names, so these aren't made of the plugin's id.
    fn skills(&mut self) -> Vec<Skill> {
        let mut kept: Vec<Skill> = Vec::new();
        for entry in self.entries("skills") {
            let name = text(&entry, "name").unwrap_or_default();
            if kept.iter().any(|skill| skill.name == name) {
                self.leave_out("skill", &name, "it has another skill with that name");
                continue;
            }
            if !self.is_bundled && OWN_SKILLS.contains(&name.as_str()) {
                self.leave_out("skill", &name, "Uncut has a skill with that name");
                continue;
            }
            let title = text(&entry, "title").unwrap_or_default();
            let title = uncut_compat::text::trim(&title);
            kept.push(Skill {
                title: if title.is_empty() { &name } else { title }.to_string(),
                name,
                description: described(&entry),
                instructions: text(&entry, "instructions").unwrap_or_default(),
                plugin: self.manifest.id.clone(),
                plugin_name: self.manifest.name.clone(),
                is_of_uncut: self.is_bundled,
            });
        }
        kept
    }
}

fn object(value: Value) -> Object {
    match value {
        Value::Object(object) => object,
        _ => Object::new(),
    }
}

fn described(entry: &Value) -> String {
    text(entry, "description").unwrap_or_default()
}

fn defaults_of(params: &Value) -> Value {
    let properties = params.get("properties").and_then(Value::as_object);
    let properties = properties.into_iter().flatten();
    let defaults = properties.filter_map(|(name, of)| Some((name, of.get("default")?)));
    defaults
        .map(|(name, default)| (name.clone(), default.clone()))
        .collect::<Object>()
        .into()
}

/// Why a component is refused. Its template isn't drawn here, but one that hides a script says
/// enough about where it comes from.
fn component_problem(entry: &Value) -> Option<String> {
    let template = text(entry, "template").unwrap_or_default();
    let css = text(entry, "css").unwrap_or_default();
    if SCRIPTY.is_match(&template) || has_script_address(&template) {
        return Some(
            "its template has a script, an event handler or an embedded page, and component \
             templates are plain HTML"
                .to_string(),
        );
    }
    if css.contains('<') {
        return Some("its css has a <, and component CSS is plain CSS".to_string());
    }
    if has_script_address(&css) {
        return Some("its css has a script URL, and component CSS is plain CSS".to_string());
    }
    let error = Schema::compile(entry.get("params")?).err()?;
    let reason = describe(&error);
    Some(format!(
        "its params use a schema that Uncut can't check: {reason}"
    ))
}

fn has_script_address(text: &str) -> bool {
    SCRIPT_ADDRESS.is_match(&plain(text))
}

impl Contributions {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// Several plugins' as one. The first with an id or a skill's name has it.
    pub fn merge<'a>(all: impl Iterator<Item = &'a Self>) -> Self {
        let mut merged = Self::default();
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for one in all {
            let mut is_new = |id: &str| ids.insert(id.to_string());
            let looks = one.looks.iter();
            let looks = looks.filter(|look| is_new(look["id"].as_str().unwrap_or_default()));
            merged.looks.extend(looks.cloned());
            let components = one.components.iter();
            let components = components.filter(|component| is_new(&component.shown.id));
            merged.components.extend(components.cloned());
            let rules = one.rules.iter().filter(|rule| is_new(&rule.id));
            merged.rules.extend(rules.cloned());
            let filters = one.filters.iter().filter(|filter| is_new(&filter.id));
            merged.filters.extend(filters.cloned());
            let shaders = one.shaders.iter().filter(|shader| is_new(&shader.id));
            merged.shaders.extend(shaders.cloned());
            let skills = one.skills.iter();
            let skills = skills.filter(|skill| names.insert(skill.name.clone()));
            merged.skills.extend(skills.cloned());
        }
        merged
    }

    /// Their names, for the interface.
    pub fn names(&self) -> Option<Contributes> {
        if self.is_empty() {
            return None;
        }
        fn some(names: impl Iterator<Item = String>) -> Option<Vec<String>> {
            let names: Vec<_> = names.collect();
            (!names.is_empty()).then_some(names)
        }
        let looks = self.looks.iter().filter_map(|look| text(look, "name"));
        let components = self.components.iter().map(|one| one.shown.name.clone());
        Some(Contributes {
            looks: looks.collect(),
            components: components.collect(),
            rules: self.rules.iter().map(|rule| rule.title.clone()).collect(),
            filters: some(self.filters.iter().map(|filter| filter.name.clone())),
            shaders: some(self.shaders.iter().map(|shader| shader.name.clone())),
            skills: some(self.skills.iter().map(Skill::label)),
        })
    }

    /// For the window.
    pub fn shown(&self) -> PluginContributions {
        let rules = self.rules.iter();
        let rules = rules.filter_map(|rule| serde_json::to_value(rule).ok());
        PluginContributions {
            looks: self.looks.clone(),
            components: self
                .components
                .iter()
                .map(|one| one.shown.clone())
                .collect(),
            rules: rules.collect(),
            filters: Some(self.filters.clone()),
            shaders: Some(self.shaders.clone()),
        }
    }
}

impl Skill {
    /// Its title and what the user types.
    fn label(&self) -> String {
        if self.title == self.name {
            return format!("/{}", self.name);
        }
        format!("{} (/{})", self.title, self.name)
    }
}
