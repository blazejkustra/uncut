//! Shader effects of a project: those its clips carry, those in its `shaders/` folder, and new ones
//! that an agent writes.

use std::path::Path;
use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value, json};
use uncut_compat::text::{trim, utf16_len};
use uncut_core::plan::agent::ShaderDef;
use uncut_model::shader::{SHADER_EFFECT, param_problems, shader_problems};
use uncut_model::{ModuleUse, Project};
use uncut_store::{LeadsOut, write_in_project};

const FOLDER: &str = "shaders";
const LARGEST_FILE: u64 = 64 * 1024;
const LONGEST_BODY: usize = 16 * 1024;
const LONGEST_TITLE: usize = 60;
const LONGEST_ABOUT: usize = 300;
const FOLDER_OUTSIDE: &str =
    "The project's shaders folder points outside the project, so nothing was written.";
const WRONG_BODY: &str = "The body is the function's arguments and its block: (uv, t, size, p) { ... return vec4f(...); }.";

static NAME: LazyLock<Regex> = LazyLock::new(|| compiled("^[a-z0-9][a-z0-9-]{0,40}$"));
static BODY: LazyLock<Regex> = LazyLock::new(|| {
    compiled(r"(?s)^\((?<arguments>[^)]*)\)\s*(?:->\s*vec4(?:f|<f32>)\s*)?(?<block>\{.*\})$")
});
static WORD: LazyLock<Regex> = LazyLock::new(|| compiled("^[A-Za-z_][A-Za-z0-9_]*$"));

fn compiled(source: &str) -> Regex {
    Regex::new(source).expect("the pattern is a constant")
}

/// By id. One of the project's folder wins over one that a clip carries.
pub fn of_project(folder: &Path, project: &Project) -> IndexMap<String, ShaderDef> {
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let effects = items.flat_map(|item| item.effects.iter().flatten());
    let carried = effects.filter_map(carried);
    let mut all: IndexMap<_, _> = carried.map(|def| (def.id.clone(), def)).collect();
    all.extend(in_folder(folder).map(|def| (def.id.clone(), def)));
    all
}

fn carried(effect: &ModuleUse) -> Option<ShaderDef> {
    let params = effect
        .params
        .as_ref()
        .filter(|_| effect.module == SHADER_EFFECT)?;
    let id = params.get("shader")?.as_str()?;
    let name = params.get("name").and_then(Value::as_str);
    let def = ShaderDef {
        id: id.to_owned(),
        name: name.unwrap_or(id).to_owned(),
        description: String::new(),
        params: params.get("fields")?.as_array()?.clone(),
        wgsl: params.get("wgsl")?.as_str()?.to_owned(),
    };
    is_good(&def).then_some(def)
}

fn is_good(def: &ShaderDef) -> bool {
    shader_problems(&def.params, &def.wgsl).is_empty()
}

/// A link that leads out of the project is no effect of it.
fn in_folder(project: &Path) -> impl Iterator<Item = ShaderDef> {
    let place = project.canonicalize().ok().and_then(|project| {
        let place = project.join(FOLDER).canonicalize().ok()?;
        (place != project && place.starts_with(&project)).then_some(place)
    });
    let entries = place.and_then(|place| std::fs::read_dir(place).ok());
    let entries = entries.into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter(|entry| {
            entry
                .metadata()
                .is_ok_and(|found| found.len() <= LARGEST_FILE)
        })
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let name = name.strip_suffix(".json")?;
            NAME.is_match(name).then(|| (name.to_owned(), entry.path()))
        })
        .collect();
    names.sort();
    names.into_iter().filter_map(|(name, path)| {
        let file: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let text = |key: &str| file[key].as_str();
        let def = ShaderDef {
            id: format!("project.{name}"),
            name: cut(text("name").unwrap_or(&name), LONGEST_TITLE),
            description: cut(text("description").unwrap_or_default(), LONGEST_ABOUT),
            params: file["params"].as_array().cloned().unwrap_or_default(),
            wgsl: text("wgsl").unwrap_or_default().to_owned(),
        };
        is_good(&def).then_some(def)
    })
}

fn cut(text: &str, length: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(length).collect();
    String::from_utf16_lossy(&units)
}

/// An effect as an agent describes it, before it was tried.
pub struct Draft {
    pub def: ShaderDef,
    name: String,
    body: String,
}

impl Draft {
    pub fn of(arguments: &Map<String, Value>) -> Result<Self, String> {
        let text = |key: &str| arguments.get(key).and_then(Value::as_str);
        let name = text("name").filter(|name| NAME.is_match(name));
        let name = name.ok_or("name must be lowercase letters, digits and dashes (1–41), e.g. heat-haze; the effect's id becomes project.<name>.")?;
        let params = arguments.get("params").and_then(Value::as_array);
        let params = params.cloned().unwrap_or_default();
        let body = text("body").unwrap_or_default();
        let wgsl = effect_of(&params, body)?;
        let words = |key: &str, most: usize| {
            let words = text(key).map(trim).filter(|words| !words.is_empty())?;
            Some(cut(words, most))
        };
        Ok(Self {
            def: ShaderDef {
                id: format!("project.{name}"),
                name: words("title", LONGEST_TITLE).unwrap_or_else(|| title_of(name)),
                description: words("description", LONGEST_ABOUT).unwrap_or_default(),
                params,
                wgsl,
            },
            name: name.to_owned(),
            body: body.to_owned(),
        })
    }

    /// Writes it into the project. Says where, and whether one with its name was there.
    pub fn save(&self, project: &Path) -> Result<(String, bool), String> {
        let file = format!("{FOLDER}/{}.json", self.name);
        let failed = |why: String| format!("Couldn't write {file}: {why}");
        let mut kept = json!({ "name": self.def.name });
        if !self.def.description.is_empty() {
            kept["description"] = self.def.description.as_str().into();
        }
        kept["params"] = self.def.params.clone().into();
        kept["wgsl"] = self.def.wgsl.as_str().into();
        kept["body"] = self.body.as_str().into();
        let text =
            serde_json::to_string_pretty(&kept).map_err(|error| failed(error.to_string()))?;
        let there = project.join(&file).symlink_metadata();
        if there.as_ref().is_ok_and(|there| !there.is_file()) {
            return Err(failed("something else has that name".to_owned()));
        }
        write_in_project(project, &file, &(text + "\n")).map_err(
            |error| match LeadsOut::is_why(&error) {
                true => FOLDER_OUTSIDE.to_owned(),
                false => failed(error.to_string()),
            },
        )?;
        Ok((file, there.is_ok()))
    }
}

/// "heat-haze" becomes "Heat haze".
fn title_of(name: &str) -> String {
    let words = name.replace('-', " ");
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_ascii_uppercase());
    first.into_iter().chain(letters).collect()
}

/// The WGSL of an effect from its parameters and `(uv, t, size, p) { … }`.
fn effect_of(params: &[Value], body: &str) -> Result<String, String> {
    if trim(body).is_empty() {
        return Err("The shader's body is empty.".to_owned());
    }
    if utf16_len(body) > LONGEST_BODY {
        let most = LONGEST_BODY / 1024;
        return Err(format!("The shader's body is over {most} KB."));
    }
    let problems = param_problems(params);
    if !problems.is_empty() {
        return Err(problems.join(" "));
    }
    let body = without_comments(body);
    let parts = BODY.captures(trim(&body)).ok_or(WRONG_BODY)?;
    let mut types = vec![
        vec!["vec2f", "vec2<f32>"],
        vec!["f32"],
        vec!["vec2f", "vec2<f32>"],
    ];
    let mut wgsl = String::new();
    if !params.is_empty() {
        types.push(vec!["Params"]);
        let fields = params.iter().map(|param| {
            let kind = if param["type"] == "color" {
                "vec3f"
            } else {
                "f32"
            };
            format!("  {}: {kind},\n", param["key"].as_str().unwrap_or_default())
        });
        wgsl = format!("struct Params {{\n{}}}\n\n", fields.collect::<String>());
    }
    let given = arguments_of(&parts["arguments"]);
    let arguments = given.iter().zip(&types).map(|((name, kind), wanted)| {
        let is_right = kind.is_none_or(|kind| wanted.contains(&kind));
        (is_right && WORD.is_match(name)).then(|| format!("{name}: {}", wanted[0]))
    });
    let arguments = arguments.collect::<Option<Vec<_>>>();
    let arguments = arguments.filter(|_| given.len() == types.len());
    let arguments = arguments.ok_or_else(|| {
        let shape = if params.is_empty() {
            "(uv, t, size), since there are no params"
        } else {
            "(uv, t, size, p), since there are params"
        };
        format!("The function's arguments have to be {shape}.")
    })?;
    let arguments = arguments.join(", ");
    let block = &parts["block"];
    wgsl += &format!("fn effect({arguments}) -> vec4f {block}");
    let wgsl = without_empty_lines(&wgsl);
    let problems = shader_problems(params, &wgsl);
    match problems.is_empty() {
        true => Ok(wgsl),
        false => Err(problems.join(" ")),
    }
}

/// Names, with their types where they are written.
fn arguments_of(written: &str) -> Vec<(&str, Option<&str>)> {
    let arguments = written.split(',').map(str::trim);
    let arguments = arguments.filter(|argument| !argument.is_empty());
    arguments
        .map(|argument| match argument.split_once(':') {
            Some((name, kind)) => (name.trim(), Some(kind.trim())),
            None => (argument, None),
        })
        .collect()
}

/// Those of blocks can hold others.
fn without_comments(source: &str) -> String {
    let mut kept = String::with_capacity(source.len());
    let mut depth = 0;
    let mut rest = source;
    while let Some(letter) = rest.chars().next() {
        if rest.starts_with("/*") {
            depth += 1;
            rest = &rest[2..];
        } else if depth > 0 && rest.starts_with("*/") {
            depth -= 1;
            kept.push(' ');
            rest = &rest[2..];
        } else if depth == 0 && rest.starts_with("//") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
        } else {
            if depth == 0 {
                kept.push(letter);
            }
            rest = &rest[letter.len_utf8()..];
        }
    }
    kept
}

/// Never two in a row.
fn without_empty_lines(source: &str) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for line in source.lines().map(str::trim_end) {
        let is_double = line.is_empty() && lines.last().is_none_or(|last| last.is_empty());
        if !is_double {
            lines.push(line);
        }
    }
    lines.join("\n").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> Vec<Value> {
        vec![
            json!({ "key": "amount", "label": "Amount", "type": "number", "min": 0, "max": 1, "default": 0.5 }),
            json!({ "key": "tint", "label": "Tint", "type": "color", "default": "#ff0000" }),
        ]
    }

    #[test]
    fn a_body_becomes_an_effect() {
        let body = "(uv, t, size, p) {\n  let c = frame(uv); // hi\n\n\n  return vec4f(mix(c.rgb, p.tint, p.amount), c.a);  \n}";
        let effect = effect_of(&params(), body).unwrap();
        let wanted = "struct Params {\n  amount: f32,\n  tint: vec3f,\n}\n\nfn effect(uv: vec2f, t: f32, size: vec2f, p: Params) -> vec4f {\n  let c = frame(uv);\n\n  return vec4f(mix(c.rgb, p.tint, p.amount), c.a);\n}";
        assert_eq!(effect, wanted);
        let plain = "(uv: vec2f, t: f32, size: vec2f) -> vec4f { return frame(uv); }";
        assert_eq!(effect_of(&[], plain).unwrap(), format!("fn effect{plain}"));
    }

    #[test]
    fn a_wrong_body_is_refused() {
        let refused = |params: &[Value], body: &str| effect_of(params, body).unwrap_err();
        assert_eq!(refused(&[], "  "), "The shader's body is empty.");
        assert_eq!(refused(&[], "nope"), WRONG_BODY);
        assert!(refused(&params(), "(uv, t) { return frame(uv); }").contains("(uv, t, size, p)"));
        assert!(
            refused(&[], "(uv: vec3f, t, size) { return frame(uv.xy); }").contains("no params")
        );
        let endless = "(uv, t, size) { while (true) {} return frame(uv); }";
        assert!(refused(&[], endless).contains("while"));
        let long = format!("(uv, t, size) {{ {} }}", " ".repeat(LONGEST_BODY));
        assert_eq!(refused(&[], &long), "The shader's body is over 16 KB.");
    }

    #[test]
    fn a_folder_that_leads_out_is_neither_read_nor_written() {
        let place = tempfile::tempdir().unwrap();
        let (project, elsewhere) = (place.path().join("a.uncut"), place.path().join("other"));
        std::fs::create_dir(&project).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        let arguments = json!({ "name": "haze", "body": "(uv, t, size) { return frame(uv); }" });
        let draft = Draft::of(arguments.as_object().unwrap()).unwrap();
        assert_eq!(
            draft.save(&project),
            Ok(("shaders/haze.json".into(), false))
        );
        assert_eq!(draft.save(&project), Ok(("shaders/haze.json".into(), true)));
        let kept: Vec<_> = in_folder(&project).collect();
        assert_eq!(
            (kept[0].id.as_str(), kept[0].name.as_str()),
            ("project.haze", "Haze")
        );
        std::fs::rename(project.join(FOLDER), elsewhere.join(FOLDER)).unwrap();
        std::os::unix::fs::symlink(elsewhere.join(FOLDER), project.join(FOLDER)).unwrap();
        assert_eq!(in_folder(&project).count(), 0);
        assert!(draft.save(&project).unwrap_err().contains("points outside"));
    }
}
