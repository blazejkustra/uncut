//! `POST /v1/images/generations` answers `{data: [{b64_json}], usage: {input_tokens,
//! output_tokens}}`. The estimate uses the published tokens of a picture at medium quality.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::Method;
use serde_json::{Value, json};
use uncut_compat::text::utf16_len;
use uncut_protocol::{GenerateKind, KeyProvider};

use super::web::read_json;
use super::{About, Generated, Input, Job, NewFile, with_extension};
use crate::generators::spend::rounded;

const SIZES: [&str; 3] = ["1536x1024", "1024x1024", "1024x1536"];
const SQUARE_TOKENS: f64 = 1056.0;
const WIDE_TOKENS: f64 = 1584.0;
const DOLLARS_PER_MADE_TOKEN: f64 = 30.0 / 1e6;
const DOLLARS_PER_READ_TOKEN: f64 = 5.0 / 1e6;
const LETTERS_PER_TOKEN: f64 = 4.0;
const SHORTEST_PICTURE: usize = 8;

pub const ABOUT: About = About {
    id: "generate.gpt-image",
    name: "GPT Image",
    provider: KeyProvider::OpenAi,
    model: "gpt-image-2",
    kind: GenerateKind::Image,
    sizes: &SIZES,
    seconds: &[],
    billing: "Billed to your OpenAI key, about $0.03 to $0.05 a picture",
};

pub fn problem(input: &Input) -> Option<String> {
    let size = input.size.as_deref().unwrap_or(SIZES[0]);
    let is_known = SIZES.contains(&size);
    (!is_known).then(|| format!("size must be one of {}.", SIZES.join(", ")))
}

pub fn estimate(input: &Input) -> f64 {
    let made = match input.size.as_deref() {
        Some("1024x1024") => SQUARE_TOKENS,
        _ => WIDE_TOKENS,
    };
    let read = utf16_len(&input.prompt) as f64 / LETTERS_PER_TOKEN;
    rounded(made * DOLLARS_PER_MADE_TOKEN + read * DOLLARS_PER_READ_TOKEN)
}

pub async fn generate(input: &Input, job: &Job<'_>) -> Result<Generated, String> {
    let service = job.service;
    (job.status)("Asking GPT Image…");
    let url = service.base.join("/v1/images/generations");
    let url = url.map_err(|error| error.to_string())?;
    let body = json!({
        "model": ABOUT.model,
        "prompt": input.prompt,
        "size": input.size.as_deref().unwrap_or(SIZES[0]),
        "quality": "medium",
        "n": 1,
    });
    let request = job.web.request(Method::POST, url)?;
    let request = request
        .header("content-type", "application/json")
        .body(body.to_string());
    (job.sent)();
    let response = job.web.send(service, job.key, request).await?;
    let answer = read_json(service, response, job.key).await?;
    let picture = answer.pointer("/data/0/b64_json").and_then(Value::as_str);
    let picture = picture.filter(|picture| !picture.is_empty());
    let picture = picture.ok_or("OpenAI's reply has no picture in it.")?;
    let picture = STANDARD.decode(picture);
    let picture = picture.map_err(|_| "OpenAI's picture can't be read.")?;
    if picture.len() < SHORTEST_PICTURE {
        return Err("OpenAI's picture is empty.".into());
    }
    let file = NewFile::write(with_extension(job.out, "png"), &picture).await?;
    Ok(Generated {
        file,
        model: ABOUT.model.into(),
        cost: cost_in(&answer).unwrap_or_else(|| estimate(input)),
    })
}

fn cost_in(answer: &Value) -> Option<f64> {
    let tokens = |key: &str| answer.get("usage")?.get(key)?.as_f64();
    let made = tokens("output_tokens").filter(|made| *made > 0.0)?;
    let read = tokens("input_tokens").unwrap_or_default();
    Some(rounded(
        made * DOLLARS_PER_MADE_TOKEN + read * DOLLARS_PER_READ_TOKEN,
    ))
}
