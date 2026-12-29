//! What `modules_list` tells of the modules, the shader effects and the plugins.

use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::{Captures, Regex};
use serde_json::{Map, Value, json};
use uncut_compat::json::is_truthy;
use uncut_compat::text::utf16_len;
use uncut_model::{Module, Modules};
use uncut_plugins::{Broken, Contributions, Discovery, Plugin, is_approved};
use uncut_protocol::ContributedShader;
use uncut_store::PluginApproval;

/// Kinds and modules that are valid in a project and that the preview has nothing to show for.
const UNSEEN_KINDS: [&str; 5] = [
    "analyzer",
    "capture-source",
    "effect",
    "generator",
    "plugin",
];
const UNSEEN: [&str; 2] = ["component.zoom-pan", "transition.cut"];
const NOT_DRAWN: [(&str, &str); 1] = [(
    "component.zoom-pan",
    "not drawn: zoom and pan a clip with its scale and x / y keys instead (D75)",
)];
const LOOK_UNITS: &str = "size and y: share of the canvas height; x and w: share of its width; span: x = safe margin, w = width minus twice it; stroke, shadow and background lengths: em of the font size (an item's own style fields are canvas px)";
const NOT_ALLOWED: &str = "Installed, but the user hasn't allowed it yet: its tools aren't available until they do (Uncut > Settings…, the Capture step, Plugins).";
const LONGEST_NAME: usize = 80;
const LONGEST_PROBLEM: usize = 300;

/// The numbers of decisions mean nothing to an agent.
static DECISIONS: LazyLock<[(Regex, &str); 4]> = LazyLock::new(|| {
    [
        (compiled(r" ?\((?:ID(?:, ?)?)+\)"), ""),
        (compiled(r"[,;] ?ID(?<after>[)\]:;,])"), "$after"),
        (compiled(r"\(ID[:;,] ?"), "("),
        (compiled(r" ID\.(?<after>\s|$)"), "$after"),
    ]
});

static FIRST_DECISION: LazyLock<Regex> = LazyLock::new(|| compiled("^ID: (?<first>.)"));

fn compiled(source: &str) -> Regex {
    let source = source.replace("ID", r"D\d{2,3}(?:[–-]D\d{2,3})?");
    Regex::new(&source).expect("the pattern is a constant")
}

fn without_decisions(text: &str) -> String {
    let after = |found: &Captures| found["first"].to_uppercase();
    let mut text = FIRST_DECISION.replace(text, after).into_owned();
    for (pattern, replacement) in &*DECISIONS {
        text = pattern.replace_all(&text, *replacement).into_owned();
    }
    text
}

/// An object of what is there.
fn object(fields: impl IntoIterator<Item = (&'static str, Option<Value>)>) -> Value {
    let there = fields
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_owned(), value?)));
    Value::Object(there.collect())
}

fn if_any(list: &[impl serde::Serialize]) -> Option<Value> {
    (!list.is_empty()).then(|| json!(list))
}

pub fn built_in(modules: &Modules, kind: Option<&str>) -> Vec<Value> {
    let asked = modules
        .iter()
        .filter(|module| kind.is_none_or(|kind| module.kind == kind));
    asked.map(built_in_row).collect()
}

fn built_in_row(module: &Module) -> Value {
    let field = |key: &str| module.manifest.get(key).filter(|value| is_truthy(value));
    let about = module.manifest.get("description").and_then(Value::as_str);
    let not_drawn = NOT_DRAWN.iter().find(|(id, _)| *id == module.id);
    let is_seen =
        !UNSEEN_KINDS.contains(&module.kind.as_str()) && !UNSEEN.contains(&module.id.as_str());
    let component = field("component").filter(|_| module.kind == "component");
    object([
        ("id", Some(module.id.as_str().into())),
        ("kind", Some(module.kind.as_str().into())),
        ("name", module.manifest.get("name").cloned()),
        ("source", Some("builtin".into())),
        (
            "description",
            about.map(|about| without_decisions(about).into()),
        ),
        ("params", field("params").cloned()),
        ("transition", field("transition").cloned()),
        (
            "look",
            field("look")
                .filter(|_| module.kind == "text-style")
                .map(|look| look_row(&module.manifest, look)),
        ),
        (
            "component",
            component.filter(|component| component.is_object()).cloned(),
        ),
        ("notDrawn", not_drawn.map(|(_, why)| (*why).into())),
        ("showsInPreview", Some(is_seen.into())),
    ])
}

/// A look with what it takes when its manifest doesn't say.
fn look_row(manifest: &Map<String, Value>, own: &Value) -> Value {
    let mut look = json!({
        "font": "sans",
        "tracking": 0,
        "lineHeight": 1.1,
        "color": "fg",
        "text": manifest.get("name"),
    });
    for (key, value) in own.as_object().into_iter().flatten() {
        look[key] = value.clone();
    }
    look["units"] = LOOK_UNITS.into();
    look
}

/// A shader effect: its values, and how a clip gets it.
pub fn shader(id: &str, name: &str, about: &str, params: &[Value]) -> Map<String, Value> {
    let params = params.iter().map(|param| {
        let of_number = |key: &str| match param["type"] == "number" {
            true => param.get(key).cloned(),
            false => None,
        };
        object([
            ("key", param.get("key").cloned()),
            ("label", param.get("label").cloned()),
            ("type", param.get("type").cloned()),
            ("min", of_number("min")),
            ("max", of_number("max")),
            ("default", param.get("default").cloned()),
        ])
    });
    let note = format!(
        r#"A GPU shader effect: timeline_edit update_item effects [... the clip's other effects, {{"module": "effect.shader", "params": {{"shader": "{id}", "values": {{<param>: <value>}}}}}}]; Uncut fills in its code. One per clip; drawn with WebGPU (an export refuses on a Mac without it)."#
    );
    let fields = [
        ("id", id.into()),
        ("name", name.into()),
        ("description", about.into()),
        ("params", params.collect()),
        ("note", note.into()),
    ];
    let fields = fields.map(|(key, value): (_, Value)| (key.to_owned(), value));
    fields.into_iter().collect()
}

pub fn plugins(
    found: &Discovery,
    approvals: &IndexMap<String, PluginApproval>,
    kind: Option<&str>,
) -> Vec<Value> {
    let is_allowed = |plugin: &Plugin| is_approved(plugin, approvals.get(plugin.id()));
    let is_every_kind = kind.is_none_or(|kind| kind == "plugin");
    let asked = found
        .plugins
        .iter()
        .filter(|plugin| is_every_kind || kind == Some(plugin.manifest.kind.as_str()));
    let mut rows: Vec<_> = asked
        .map(|plugin| match is_allowed(plugin) {
            true => allowed_row(plugin),
            false => waiting_row(plugin),
        })
        .collect();
    let allowed = found.plugins.iter().filter(|plugin| is_allowed(plugin));
    match kind {
        Some("text-style") => rows.extend(allowed.flat_map(looks_of)),
        Some("component") => rows.extend(allowed.flat_map(components_of)),
        _ => {}
    }
    if is_every_kind {
        rows.extend(found.broken.iter().map(broken_row));
    }
    rows
}

fn allowed_row(plugin: &Plugin) -> Value {
    let manifest = &plugin.manifest;
    let about = manifest.description.as_deref();
    let about = about.filter(|about| !about.is_empty());
    let tools: Vec<_> = plugin.tools.iter().map(|tool| &tool.name).collect();
    let adds = &plugin.contributions;
    let generators = manifest.all.get("generators").and_then(Value::as_array);
    let generators = generators.filter(|_| manifest.kind == "generator");
    object([
        ("id", Some(plugin.id().into())),
        ("kind", Some(manifest.kind.as_str().into())),
        ("name", Some(plugin.name().into())),
        ("description", about.map(Value::from)),
        ("version", Some(manifest.version.as_str().into())),
        ("source", Some(json!(plugin.source))),
        ("plugin", Some(true.into())),
        ("approved", Some(true.into())),
        ("capabilities", Some(json!(manifest.capabilities))),
        ("tools", Some(json!(tools))),
        ("contributes", (!adds.is_empty()).then(|| added(adds))),
        (
            "generators",
            generators.map(|all| all.iter().map(generator).collect()),
        ),
        ("warnings", if_any(&plugin.warnings)),
    ])
}

fn waiting_row(plugin: &Plugin) -> Value {
    json!({
        "id": plugin.id(),
        "kind": plugin.manifest.kind,
        "name": cut(plugin.name(), LONGEST_NAME),
        "source": plugin.source,
        "plugin": true,
        "approved": false,
        "note": NOT_ALLOWED,
    })
}

fn broken_row(broken: &Broken) -> Value {
    let id = broken.id.clone().unwrap_or_else(|| broken.folder.name());
    json!({
        "id": cut(&id, LONGEST_NAME),
        "source": broken.source,
        "plugin": true,
        "skipped": true,
        "warnings": [cut(&broken.problem, LONGEST_PROBLEM)],
    })
}

fn cut(text: &str, length: usize) -> String {
    if utf16_len(text) <= length {
        return text.to_owned();
    }
    let units: Vec<u16> = text.encode_utf16().take(length).collect();
    String::from_utf16_lossy(&units)
}

fn looks_of(plugin: &Plugin) -> Vec<Value> {
    let looks = plugin.contributions.looks.iter();
    let row = |look: &Value| {
        let id = look["id"].as_str().unwrap_or_default();
        let note = format!(
            "From the plugin {}: insert_text with look {id}; the text carries the whole look, so it keeps drawing if the plugin goes.",
            plugin.name()
        );
        json!({
            "id": id,
            "kind": "text-style",
            "name": look["name"],
            "description": look["description"],
            "source": plugin.source,
            "plugin": plugin.id(),
            "note": note,
        })
    };
    looks.map(row).collect()
}

fn components_of(plugin: &Plugin) -> Vec<Value> {
    let components = plugin.contributions.components.iter();
    let note = format!(
        "From the plugin {}: the user adds it from the Elements tab (it becomes a graphic item whose props are these params; you can change them with update_item).",
        plugin.name()
    );
    let row = |component: &uncut_plugins::Component| {
        let shown = &component.shown;
        json!({
            "id": shown.id,
            "kind": "component",
            "name": shown.name,
            "description": shown.description,
            "source": plugin.source,
            "plugin": plugin.id(),
            "params": shown.params,
            "note": note,
        })
    };
    components.map(row).collect()
}

fn added(all: &Contributions) -> Value {
    let looks = all.looks.iter().map(|look| {
        json!({ "id": look["id"], "name": look["name"], "description": look["description"] })
    });
    let components = all.components.iter().map(|component| {
        let shown = &component.shown;
        json!({
            "id": shown.id,
            "name": shown.name,
            "description": shown.description,
            "params": shown.params,
        })
    });
    let checks = all.rules.iter().map(|rule| {
        json!({
            "id": rule.id,
            "title": rule.title,
            "description": rule.description,
            "severity": rule.severity,
        })
    });
    let filters = all.filters.iter().map(|filter| {
        let id = &filter.id;
        json!({
            "id": id,
            "name": filter.name,
            "description": filter.description,
            "note": format!(r#"effect.look with look "{id}" and its definition as custom (the clip carries it)"#),
            "custom": filter.look,
        })
    });
    let of_plugin = |one: &ContributedShader| {
        Value::Object(shader(&one.id, &one.name, &one.description, &one.params))
    };
    let skills = all.skills.iter().map(|skill| {
        let name = &skill.name;
        json!({
            "name": name,
            "description": skill.description,
            "note": format!(r#"skill_read {{"name": "{name}"}} gives its instructions"#),
        })
    });
    let some = |rows: Vec<Value>| if_any(&rows);
    object([
        ("looks", Some(looks.collect())),
        ("components", Some(components.collect())),
        ("checks", Some(checks.collect())),
        ("filters", some(filters.collect())),
        ("shaders", some(all.shaders.iter().map(of_plugin).collect())),
        ("skills", some(skills.collect())),
    ])
}

/// What `generate_media` takes for a generator of a plugin.
fn generator(declared: &Value) -> Value {
    let there = |key: &str| declared.get(key).filter(|value| is_truthy(value)).cloned();
    let options = declared["options"].as_array().into_iter().flatten();
    let options = options.map(|option| {
        let is_dynamic = is_truthy(&option["dynamic"]);
        let choices = option["choices"]
            .as_array()
            .filter(|_| option["type"] == "choice");
        let values = match choices {
            _ if is_dynamic => Some("the user's own (a name or id)".into()),
            Some(all) => Some(all.iter().map(|choice| choice["value"].clone()).collect()),
            None => None,
        };
        let about = option.get("description").filter(|about| is_truthy(about));
        object([
            ("id", option.get("id").cloned()),
            ("type", option.get("type").cloned()),
            ("description", about.cloned()),
            ("values", values),
            ("default", option.get("default").cloned()),
        ])
    });
    let id = declared["id"].as_str().unwrap_or_default();
    let seconds = declared.get("seconds").filter(|seconds| seconds.is_array());
    object([
        ("generator", Some(format!("generate.{id}").into())),
        ("name", declared.get("name").cloned()),
        ("media", declared.get("media").cloned()),
        ("key", declared.get("provider").cloned()),
        ("model", there("model")),
        ("billing", declared.get("billing").cloned()),
        ("prompt", there("promptLabel")),
        ("seconds", seconds.cloned()),
        ("options", Some(options.collect())),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decisions_are_taken_out_of_descriptions() {
        let shown = |text: &str| without_decisions(text);
        assert_eq!(shown("A title (D80, D91)."), "A title.");
        assert_eq!(shown("Blur (soft; D83–D88) here"), "Blur (soft) here");
        assert_eq!(shown("Moves (D75: with keys)"), "Moves (with keys)");
        assert_eq!(shown("It moves D75. Then"), "It moves Then");
        assert_eq!(shown("D80–D83: a look"), "A look");
        assert_eq!(shown("4D100 stays"), "4D100 stays");
    }

    #[test]
    fn every_module_says_whether_the_preview_has_it() {
        let modules = crate::modules(None).unwrap();
        let rows = built_in(&modules, None);
        let unseen = rows.iter().filter(|row| row["showsInPreview"] == false);
        assert_eq!((rows.len(), unseen.count()), (124, 35));
        let looks = built_in(&modules, Some("text-style"));
        let title = looks.iter().find(|row| row["id"] == "text.big-title");
        let look = &title.unwrap()["look"];
        assert_eq!(
            (&look["font"], &look["size"]),
            (&json!("DM Sans"), &json!(0.15))
        );
    }
}
