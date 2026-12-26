//! The generators that plugins add, from their manifests.

use std::collections::HashSet;

use serde_json::{Map, Value};
use uncut_compat::json;
use uncut_compat::text::{trim, utf16_len};
use uncut_protocol::{
    GenerateKind, GenerateOptions, GeneratorChoice, GeneratorOption, GeneratorOptionKind,
    GeneratorPlugin, GeneratorPrice, KeyProvider, OptionValue, PriceUnit,
};

use super::services;
use super::spend::rounded;
use crate::discovery::Plugin;
use crate::manifest::text;

/// What a plugin whose generators use a key has to ask for.
const NEEDED: [&str; 2] = ["network", "api-key"];
const LOCAL: &str = "local";
const DEFAULT_TOOL: &str = "generate";
const DEFAULT_PROMPT: u32 = 4000;
const LONGEST_OPTION: usize = 80;
const MOST_CHOICES: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct PluginGenerator {
    /// `generate.` and its id in the manifest.
    pub id: String,
    /// Its id in the manifest, which the plugin's tool gets.
    pub local_id: String,
    pub plugin: GeneratorPlugin,
    pub name: String,
    pub media: GenerateKind,
    /// None for one that runs on this computer.
    pub provider: Option<KeyProvider>,
    pub model: Option<String>,
    pub billing: String,
    pub tool: String,
    pub prompt_label: Option<String>,
    pub placeholder: Option<String>,
    /// In UTF-16 units.
    pub longest_prompt: u32,
    pub seconds: Option<Vec<f64>>,
    pub options: Vec<GeneratorOption>,
    pub price: GeneratorPrice,
}

/// The generators of these plugins in order, and why others are left out.
pub fn generators_of(plugins: &[Plugin], taken: &[&str]) -> (Vec<PluginGenerator>, Vec<String>) {
    let mut taken: HashSet<String> = taken.iter().map(|id| (*id).to_string()).collect();
    let mut generators = Vec::new();
    let mut skipped = Vec::new();
    for plugin in plugins {
        let declared = plugin.manifest.all.get("generators");
        let declared = declared.and_then(Value::as_array);
        let declared = declared.map(Vec::as_slice).unwrap_or_default();
        let is_local = |declared: &Value| text(declared, "provider").as_deref() == Some(LOCAL);
        let missing: Vec<_> = NEEDED.into_iter().filter(|one| !plugin.may(one)).collect();
        if !missing.is_empty() && !declared.iter().all(is_local) {
            let ending = if missing.len() > 1 { "ies" } else { "y" };
            skipped.push(format!(
                "{}'s generators need the {} capabilit{ending}.",
                plugin.name(),
                missing.join(" and ")
            ));
        }
        for declared in declared {
            if !is_local(declared) && !missing.is_empty() {
                continue;
            }
            match read(plugin, declared, &taken) {
                Ok(generator) => {
                    taken.insert(generator.id.clone());
                    generators.push(generator);
                }
                Err(reason) => skipped.push(reason),
            }
        }
    }
    (generators, skipped)
}

fn read(
    plugin: &Plugin,
    declared: &Value,
    taken: &HashSet<String>,
) -> Result<PluginGenerator, String> {
    let local_id = text(declared, "id").unwrap_or_default();
    let left_out = |reason: &str| {
        let name = plugin.name();
        format!("{name}'s generator {local_id} is left out: {reason}.")
    };
    let id = format!("generate.{local_id}");
    if taken.contains(&id) {
        return Err(left_out("another generator has that id"));
    }
    let provider = text(declared, "provider").unwrap_or_default();
    let known = provider_of(&provider);
    if provider != LOCAL && known.is_none() {
        return Err(left_out(&format!("Uncut doesn't keep keys for {provider}")));
    }
    let unreadable = |_| left_out("its description can't be read");
    let part = |key: &str| declared.get(key).cloned().unwrap_or_default();
    let options = declared.get("options").cloned();
    let options = options.unwrap_or_else(|| Value::Array(Vec::new()));
    let seconds = part("seconds");
    let seconds = seconds.as_array().filter(|seconds| !seconds.is_empty());
    let longest_prompt = declared.get("maxPrompt").and_then(Value::as_f64);
    Ok(PluginGenerator {
        plugin: GeneratorPlugin {
            id: plugin.id().into(),
            name: plugin.name().into(),
        },
        name: text(declared, "name").unwrap_or_default(),
        media: serde_json::from_value(part("media")).map_err(unreadable)?,
        provider: known,
        model: text(declared, "model"),
        billing: text(declared, "billing").unwrap_or_default(),
        tool: text(declared, "tool").unwrap_or_else(|| DEFAULT_TOOL.into()),
        prompt_label: text(declared, "promptLabel"),
        placeholder: text(declared, "placeholder"),
        longest_prompt: longest_prompt.map_or(DEFAULT_PROMPT, |most| most as u32),
        seconds: seconds.map(|all| all.iter().filter_map(Value::as_f64).collect()),
        options: serde_json::from_value(options).map_err(unreadable)?,
        price: serde_json::from_value(part("price")).map_err(unreadable)?,
        id,
        local_id,
    })
}

fn provider_of(name: &str) -> Option<KeyProvider> {
    let provider: KeyProvider = serde_json::from_value(name.into()).ok()?;
    services::takes_keys(provider).then_some(provider)
}

impl PluginGenerator {
    pub fn option(&self, id: &str) -> Option<&GeneratorOption> {
        self.options.iter().find(|option| option.id == id)
    }

    /// The asked options with the defaults of the others, or what is wrong.
    pub fn check_options(&self, asked: Option<&Value>) -> Result<GenerateOptions, String> {
        let nothing = Map::new();
        let asked = match asked {
            None => &nothing,
            Some(Value::Object(asked)) => asked,
            Some(_) => return Err("options must be an object of option values.".into()),
        };
        if let Some(unknown) = asked.keys().find(|id| self.option(id).is_none()) {
            let known: Vec<_> = self
                .options
                .iter()
                .map(|option| option.id.as_str())
                .collect();
            return Err(if known.is_empty() {
                format!("{} takes no options.", self.name)
            } else {
                let known = known.join(", ");
                format!(
                    "{} has no option {unknown}; its options are {known}.",
                    self.name
                )
            });
        }
        let mut checked = GenerateOptions::new();
        for option in &self.options {
            if let Some(value) = check_option(option, asked.get(&option.id))? {
                checked.insert(option.id.clone(), value);
            }
        }
        Ok(checked)
    }

    /// Within its shortest and longest.
    pub fn check_seconds(&self, asked: Option<f64>) -> Result<Option<f64>, String> {
        let Some(asked) = asked else {
            return Ok(self.first_seconds());
        };
        let Some(seconds) = &self.seconds else {
            return Err(format!("{} takes no length (seconds).", self.name));
        };
        let shortest = seconds.iter().copied().fold(f64::INFINITY, f64::min);
        let longest = seconds.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if (shortest..=longest).contains(&asked) {
            return Ok(Some(asked));
        }
        let (shortest, longest) = (json::number(shortest), json::number(longest));
        Err(format!("seconds must be from {shortest} to {longest}."))
    }

    fn first_seconds(&self) -> Option<f64> {
        self.seconds.as_ref()?.first().copied()
    }

    /// In dollars.
    pub fn estimate(&self, prompt: &str, seconds: Option<f64>, options: &GenerateOptions) -> f64 {
        let other = self
            .price
            .by
            .as_ref()
            .and_then(|by| match options.get(&by.option)? {
                OptionValue::Choice(value) => by.usd.get(value).copied(),
                OptionValue::Toggle(_) => None,
            });
        let units = match self.price.unit {
            PriceUnit::Character => utf16_len(prompt) as f64,
            PriceUnit::Second => seconds.or_else(|| self.first_seconds()).unwrap_or_default(),
        };
        rounded(other.unwrap_or(self.price.usd) * units)
    }
}

fn check_option(
    option: &GeneratorOption,
    asked: Option<&Value>,
) -> Result<Option<OptionValue>, String> {
    let id = &option.id;
    let is_dynamic = option.dynamic == Some(true);
    let choices = option.choices.as_deref().unwrap_or_default();
    if option.kind == GeneratorOptionKind::Toggle {
        let default = option.default == Some(OptionValue::Toggle(true));
        return match asked {
            None => Ok(Some(OptionValue::Toggle(default))),
            Some(Value::Bool(value)) => Ok(Some(OptionValue::Toggle(*value))),
            Some(_) => Err(format!("{id} is true or false.")),
        };
    }
    let Some(asked) = asked else {
        let default = match &option.default {
            Some(OptionValue::Choice(default)) => Some(default.clone()),
            _ if is_dynamic => None,
            _ => choices.first().map(|choice| choice.value.clone()),
        };
        return Ok(default.map(OptionValue::Choice));
    };
    let value = asked.as_str().filter(|value| !trim(value).is_empty());
    let value = value.ok_or_else(|| format!("{id} must be one of its values, as a string."))?;
    if is_dynamic {
        if utf16_len(value) > LONGEST_OPTION || value.contains(|one: char| one.is_ascii_control()) {
            return Err(format!("{id} is too long or has control characters."));
        }
    } else if !choices.iter().any(|choice| choice.value == value) {
        let values: Vec<_> = choices.iter().map(|choice| choice.value.as_str()).collect();
        return Err(format!("{id} must be one of {}.", values.join(", ")));
    }
    Ok(Some(OptionValue::Choice(trim(value).into())))
}

/// The choices a plugin answered with, as far as they can be used.
pub fn read_choices(answer: Option<&Value>) -> Option<Vec<GeneratorChoice>> {
    let listed = answer?.get("choices")?.as_array()?;
    let readable = listed.iter().filter_map(|choice| {
        let (value, label) = (text(choice, "value")?, text(choice, "label")?);
        let is_usable = !value.is_empty() && utf16_len(&value) <= LONGEST_OPTION;
        is_usable.then(|| shown_choice(value, &label))
    });
    Some(readable.take(MOST_CHOICES).collect())
}

pub fn shown_choice(value: String, label: &str) -> GeneratorChoice {
    let label = label.replace(|one: char| one.is_ascii_control(), " ");
    GeneratorChoice {
        value,
        label: uncut_compat::text::first_units(&label, LONGEST_OPTION),
    }
}
