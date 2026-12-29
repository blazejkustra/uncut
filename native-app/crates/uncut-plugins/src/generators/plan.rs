//! Checks a request before anything is sent.

use serde_json::{Map, Value};
use uncut_compat::json::to_text;
use uncut_compat::text::{trim, utf16_len};
use uncut_protocol::{GenerateKind, GenerateOptions, KeyProvider};

use super::error::{GenerateError, GenerateReason};
use super::services::OwnGenerator;
use super::{Generators, PluginGenerator, drawn};

const LONGEST_PROMPT: u32 = 4000;

/// A request that can be carried out.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub generator: String,
    pub prompt: String,
    pub kind: GenerateKind,
    pub size: Option<String>,
    pub seconds: Option<f64>,
    /// What the user calls the result.
    pub name: Option<String>,
    /// Of a plugin's generator, with the defaults.
    pub options: GenerateOptions,
    /// A drawing that the agent made itself.
    pub content: Option<String>,
    /// In dollars.
    pub estimate: f64,
}

pub struct Planned {
    pub plan: Plan,
    /// Whose key it costs.
    pub provider: Option<KeyProvider>,
}

type Refused = GenerateError;

impl Generators {
    /// `asked` is what the interface or the agent sent, unchecked.
    pub async fn plan(&self, asked: &Map<String, Value>) -> Result<Planned, Refused> {
        let of_plugins = self.of_plugins().await;
        let id = asked.get("generator").and_then(Value::as_str);
        let id = id.unwrap_or_default();
        let from_plugin = of_plugins.iter().find(|one| one.id == id);
        let own = OwnGenerator::with_id(id);
        if from_plugin.is_none() && own.is_none() && id != drawn::ID {
            return Err(unknown(&of_plugins));
        }
        let plan = read(asked, id, from_plugin)?;
        let not_drawn = plan.content.is_some() && id != drawn::ID;
        if not_drawn {
            return Err(bad(format!("content is only for {}.", drawn::ID)));
        }
        match (from_plugin, own) {
            (Some(generator), _) => of_plugin(plan, generator, asked.get("options")),
            (None, Some(generator)) => {
                let input = plan.input();
                if let Some(problem) = generator.problem(&input) {
                    return Err(bad(problem));
                }
                Ok(Planned {
                    provider: Some(generator.about().provider),
                    plan: Plan {
                        estimate: generator.estimate(&input),
                        ..plan
                    },
                })
            }
            (None, None) => of_drawing(plan),
        }
    }
}

fn unknown(of_plugins: &[PluginGenerator]) -> Refused {
    let own = OwnGenerator::ALL.iter().map(|one| one.about().id);
    let of_plugins = of_plugins.iter().map(|one| one.id.as_str());
    let all: Vec<_> = own.chain([drawn::ID]).chain(of_plugins).collect();
    GenerateError::new(
        GenerateReason::UnknownGenerator,
        format!("generator must be one of {}.", all.join(", ")),
    )
}

fn read(
    asked: &Map<String, Value>,
    id: &str,
    from_plugin: Option<&PluginGenerator>,
) -> Result<Plan, Refused> {
    let prompt = asked.get("prompt").and_then(Value::as_str);
    let prompt = trim(prompt.unwrap_or_default());
    if prompt.is_empty() {
        return Err(bad("Write a prompt first: what should it make?"));
    }
    let longest = from_plugin.map_or(LONGEST_PROMPT, |one| one.longest_prompt);
    if utf16_len(prompt) > longest as usize {
        let label = from_plugin.and_then(|one| one.prompt_label.as_deref());
        let label = label.unwrap_or("prompt").to_lowercase();
        return Err(bad(format!("The {label} is over {longest} characters.")));
    }
    let size = optional_text(
        asked,
        "size",
        "size must be a string, e.g. 1536x1024 or 16:9.",
    )?;
    let seconds = match asked.get("seconds") {
        None => None,
        Some(seconds) => {
            let seconds = seconds.as_f64().filter(|seconds| *seconds > 0.0);
            Some(seconds.ok_or_else(|| bad("seconds must be a positive number."))?)
        }
    };
    let name = optional_text(asked, "name", "name must be a string.")?;
    let content = optional_text(asked, "content", "content must be the SVG as a string.")?;
    if asked.contains_key("options") && from_plugin.is_none() {
        return Err(bad(format!(
            "options are only for a plugin's generators; {id} takes size and seconds."
        )));
    }
    Ok(Plan {
        generator: id.into(),
        prompt: prompt.into(),
        kind: kind_of(asked.get("kind"), id, from_plugin)?,
        size: size.map(Into::into),
        seconds,
        name: name
            .map(trim)
            .filter(|name| !name.is_empty())
            .map(Into::into),
        options: GenerateOptions::new(),
        content: content
            .filter(|text| !trim(text).is_empty())
            .map(Into::into),
        estimate: 0.0,
    })
}

fn optional_text<'a>(
    asked: &'a Map<String, Value>,
    key: &str,
    problem: &str,
) -> Result<Option<&'a str>, Refused> {
    let value = asked
        .get(key)
        .map(|value| value.as_str().ok_or_else(|| bad(problem)));
    value.transpose()
}

/// Every generator makes one kind.
fn kind_of(
    asked: Option<&Value>,
    id: &str,
    from_plugin: Option<&PluginGenerator>,
) -> Result<GenerateKind, Refused> {
    let own = OwnGenerator::with_id(id).map(OwnGenerator::about);
    let (name, made) = match (from_plugin, own) {
        (Some(generator), _) => (generator.name.as_str(), generator.media),
        (None, Some(about)) => (about.name, about.kind),
        (None, None) if asked.is_some_and(|kind| kind == "video") => {
            return Ok(GenerateKind::Video);
        }
        (None, None) => ("The SVG generator", GenerateKind::Image),
    };
    let Some(asked) = asked else {
        return Ok(made);
    };
    if serde_json::from_value(asked.clone()).is_ok_and(|asked: GenerateKind| asked == made) {
        return Ok(made);
    }
    let (kind, words) = described(made);
    let asked = to_text(asked);
    let instead = match asked.as_str() {
        "image" => "pictures",
        "video" => "video",
        "audio" => "sound",
        other => other,
    };
    Err(bad(format!(
        "{name} makes {words}, not {instead} (kind {kind})."
    )))
}

fn described(kind: GenerateKind) -> (&'static str, &'static str) {
    match kind {
        GenerateKind::Image => ("image", "pictures"),
        GenerateKind::Video => ("video", "video"),
        GenerateKind::Audio => ("audio", "sound"),
    }
}

fn of_plugin(
    plan: Plan,
    generator: &PluginGenerator,
    options: Option<&Value>,
) -> Result<Planned, Refused> {
    if plan.size.is_some() {
        return Err(bad(format!("{} takes no size.", generator.name)));
    }
    let seconds = generator.check_seconds(plan.seconds).map_err(bad)?;
    let options = generator.check_options(options).map_err(bad)?;
    Ok(Planned {
        provider: generator.provider,
        plan: Plan {
            estimate: generator.estimate(&plan.prompt, seconds, &options),
            seconds,
            options,
            ..plan
        },
    })
}

fn of_drawing(plan: Plan) -> Result<Planned, Refused> {
    if drawn::pixels(plan.size.as_deref(), (1, 1)).is_none() {
        return Err(bad(
            "size must be canvas or WIDTHxHEIGHT, e.g. 1920x1080 (16 to 4096 a side).",
        ));
    }
    if plan.kind == GenerateKind::Video
        && plan.seconds.is_some_and(|seconds| seconds > drawn::LONGEST)
    {
        let longest = drawn::LONGEST;
        return Err(bad(format!("An animation is at most {longest} seconds.")));
    }
    Ok(Planned {
        plan,
        provider: None,
    })
}

fn bad(message: impl Into<String>) -> Refused {
    GenerateError::bad(message)
}
