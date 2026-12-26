use std::collections::HashMap;
use std::io::BufRead;

use anyhow::{Context, Result, bail};
use serde_json::Value;
use uncut_compat::json;
use uncut_model::patch::Patch;

use crate::files::Input;

/// One line of a case file.
pub enum Line {
    Definition { name: String, project: Value },
    Case(Case),
}

pub struct Case {
    pub id: String,
    pub feature: String,
    pub function: String,
    pub input: Value,
    pub tolerance: String,
    pub covers: Vec<String>,
    pub expect: Option<Value>,
}

impl Case {
    /// The first part of the function's name.
    pub fn family(&self) -> &str {
        self.function.split('.').next().unwrap_or_default()
    }
}

/// Every line of an input, read when it is asked for.
pub fn read(input: Input) -> impl Iterator<Item = Result<Line>> {
    let Input { name, lines } = input;
    lines.lines().enumerate().filter_map(move |(index, line)| {
        let place = || format!("{name}, line {}", index + 1);
        match line {
            Ok(text) if text.is_empty() => None,
            Ok(text) => Some(parse(&text).with_context(place)),
            Err(error) => Some(Err(error).with_context(place)),
        }
    })
}

fn parse(text: &str) -> Result<Line> {
    let mut line = json::parse(text)?;
    let mut take = |key: &str| line.get_mut(key).map(Value::take);
    if let Some(name) = take("define") {
        return Ok(Line::Definition {
            name: text_of(name, "define")?,
            project: take("project").context("a definition needs a project")?,
        });
    }
    let mut text = |key: &str| text_of(take(key).unwrap_or_default(), key);
    Ok(Line::Case(Case {
        id: text("id")?,
        feature: text("feature")?,
        function: text("fn")?,
        tolerance: text("tolerance")?,
        input: take("input").context("a case needs an input")?,
        covers: covers_of(take("covers").as_ref()),
        expect: take("expect"),
    }))
}

fn text_of(value: Value, key: &str) -> Result<String> {
    match value {
        Value::String(text) => Ok(text),
        _ => bail!("{key:?} must be a text"),
    }
}

fn covers_of(covers: Option<&Value>) -> Vec<String> {
    let rows = covers.and_then(Value::as_array).into_iter().flatten();
    rows.filter_map(Value::as_str).map(str::to_string).collect()
}

/// The projects a file defines, by name.
#[derive(Default)]
pub struct Projects(HashMap<String, Value>);

impl Projects {
    pub fn define(&mut self, name: String, project: Value) {
        self.0.insert(name, project);
    }

    /// The project a case's input names: by name, as a patch of a named one, or in full.
    pub fn resolve(&self, reference: &Value) -> Result<Value> {
        if let Value::String(name) = reference {
            return self.named(name).cloned();
        }
        match (reference.get("base"), reference.get("patch")) {
            (Some(Value::String(base)), Some(patch)) => {
                Ok(Patch::from_value(patch)?.apply(self.named(base)?.clone())?)
            }
            _ => Ok(reference.clone()),
        }
    }

    fn named(&self, name: &str) -> Result<&Value> {
        self.0
            .get(name)
            .with_context(|| format!("unknown project {name}: its definition must come first"))
    }
}
