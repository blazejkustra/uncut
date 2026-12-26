//! The answers about the sound library: what a search finds, in which order, and the credits.

use anyhow::{Context, Result};
use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_core::library::{
    BundledSound, Candidate, Credit, Credits, Query, SoundFile, SoundKind, find_bundled,
    find_files, length_label, limit_sentence,
};
use uncut_model::{JsonField, Project};

struct Sound {
    title: String,
    tags: Vec<String>,
    is_public_domain: bool,
    seconds: Option<f64>,
}

impl Sound {
    fn read(value: &Value) -> Self {
        Self {
            title: text(value, "title").to_owned(),
            tags: texts(&value["tags"]).map(str::to_owned).collect(),
            is_public_domain: value["license"] == "cc0",
            seconds: value["seconds"].as_f64(),
        }
    }

    fn candidate(&self) -> Candidate<'_> {
        Candidate {
            title: &self.title,
            tags: &self.tags,
            is_public_domain: self.is_public_domain,
            seconds: self.seconds,
            ..Candidate::default()
        }
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn texts(value: &Value) -> impl Iterator<Item = &str> {
    list(value).filter_map(Value::as_str)
}

pub fn search(input: &Value) -> Result<Value> {
    let sounds: Vec<_> = list(&input["sounds"]).map(Sound::read).collect();
    let kind = match text(input, "kind") {
        "music" => SoundKind::Music,
        _ => SoundKind::Effect,
    };
    let answers = texts(&input["queries"]).map(|typed| {
        let query = Query::new(typed);
        let scores = sounds.iter();
        let scores = scores.map(|sound| number(query.score(&sound.candidate(), kind)));
        json!({
            "online": query.online(),
            "alias": query.alias.map(|alias| alias.id),
            "note": query.note(),
            "order": query.rank(sounds.iter().map(Sound::candidate), kind),
            "scores": scores.collect::<Vec<_>>(),
        })
    });
    Ok(answers.collect())
}

pub fn bundled(input: &Value) -> Result<Value> {
    let ids = |query| -> Value {
        let found = find_bundled(query, input["category"].as_str()).into_iter();
        found
            .map(|sound: &BundledSound| sound.id.as_str())
            .collect()
    };
    Ok(texts(&input["queries"]).map(ids).collect())
}

pub fn files(input: &Value) -> Result<Value> {
    let files: Vec<_> = list(&input["files"])
        .map(|file| SoundFile {
            name: text(file, "name"),
            path: text(file, "path"),
            extension: text(file, "extension"),
        })
        .collect();
    let queries = texts(&input["queries"]);
    Ok(queries
        .map(|query| json!(find_files(query, files.iter().copied())))
        .collect())
}

pub fn credits(project: &Value) -> Result<Value> {
    let credits = Credits::of(&Project::from_value(project.clone())?);
    let shown = |credits: &[Credit]| -> Value {
        let sources = credits.iter().map(Credit::to_source);
        sources.map(Value::Object).collect()
    };
    Ok(json!({
        "attribution": shown(&credits.attribution),
        "publicDomain": shown(&credits.public_domain),
        "openverse": credits.is_from_openverse,
        "text": credits.to_text(),
    }))
}

pub fn words(input: &Value) -> Result<Value> {
    let lengths = list(&input["seconds"]).filter_map(Value::as_f64);
    let limits = list(&input["limits"]).map(|limit| {
        let source = match text(limit, "source") {
            "freesound" => "Freesound",
            _ => "Openverse",
        };
        let left = limit["left"].as_f64().context("a time left")?;
        Ok(limit_sentence(source, limit["scope"] == "day", left))
    });
    Ok(json!({
        "lengths": lengths.map(length_label).collect::<Vec<_>>(),
        "limits": limits.collect::<Result<Vec<_>>>()?,
    }))
}
