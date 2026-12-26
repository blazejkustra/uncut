//! ElevenLabs' sound effects: `POST /v1/sound-generation` answers with an MP3 file.

use reqwest::Method;
use serde_json::json;
use uncut_compat::json::number;
use uncut_protocol::{GenerateKind, KeyProvider};

use super::web::{download, is_text, refusal};
use super::{About, Generated, Input, Job, with_extension};
use crate::generators::spend::rounded;

const SECONDS: [f64; 5] = [2.0, 5.0, 10.0, 20.0, 30.0];
const DEFAULT_SECONDS: f64 = 5.0;
const SHORTEST: f64 = 0.5;
const LONGEST: f64 = 30.0;
/// By the credits of the Creator plan.
const DOLLARS_PER_SECOND: f64 = 0.01;

pub const ABOUT: About = About {
    id: "generate.sound",
    name: "Sound effects",
    provider: KeyProvider::ElevenLabs,
    model: "eleven_text_to_sound_v2",
    kind: GenerateKind::Audio,
    sizes: &[],
    seconds: &SECONDS,
    billing: "Billed to your ElevenLabs credits, 40 a second (about $0.01)",
};

pub fn problem(input: &Input) -> Option<String> {
    let seconds = input.seconds.unwrap_or(DEFAULT_SECONDS);
    let fits = (SHORTEST..=LONGEST).contains(&seconds);
    (!fits).then(|| "seconds must be from 0.5 to 30.".into())
}

pub fn estimate(input: &Input) -> f64 {
    rounded(input.seconds.unwrap_or(DEFAULT_SECONDS) * DOLLARS_PER_SECOND)
}

pub async fn generate(input: &Input, job: &Job<'_>) -> Result<Generated, String> {
    let service = job.service;
    (job.status)("Asking ElevenLabs…");
    let url = service
        .base
        .join("/v1/sound-generation?output_format=mp3_44100_128");
    let url = url.map_err(|error| error.to_string())?;
    let body = json!({
        "text": input.prompt,
        "duration_seconds": number(input.seconds.unwrap_or(DEFAULT_SECONDS)),
        "model_id": ABOUT.model,
    });
    let request = job.web.request(Method::POST, url)?;
    let request = request
        .header("content-type", "application/json")
        .body(body.to_string());
    (job.sent)();
    let response = job.web.send(service, job.key, request).await?;
    if !response.status().is_success() {
        return Err(refusal(service, response, job.key).await);
    }
    if is_text(&response) {
        return Err("ElevenLabs answered with text instead of a sound.".into());
    }
    let path = with_extension(job.out, "mp3");
    Ok(Generated {
        file: download(service, response, path).await?,
        model: ABOUT.model.into(),
        cost: estimate(input),
    })
}
