//! Veo in the Gemini API: `POST /v1beta/models/<model>:predictLongRunning` starts an operation,
//! `GET /v1beta/<name>` tells when it is done, and the video lies at an address in the answer.

use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};
use tokio::time::Instant;
use uncut_compat::number::{parse, to_fixed};
use uncut_compat::text::first_units;
use uncut_protocol::{GenerateKind, KeyProvider};
use url::Url;

use super::web::{download, read_json, redact, refusal};
use super::{About, Generated, Input, Job, with_extension};

const SIZES: [&str; 2] = ["16:9", "9:16"];
const SECONDS: [f64; 3] = [4.0, 6.0, 8.0];
const DOLLARS_PER_SECOND: f64 = 0.4;
const LONGEST_WAIT: Duration = Duration::from_secs(10 * 60);
const REASON_SHOWN: usize = 300;

pub const ABOUT: About = About {
    id: "generate.veo",
    name: "Veo",
    provider: KeyProvider::Google,
    model: "veo-3.1-generate-preview",
    kind: GenerateKind::Video,
    sizes: &SIZES,
    seconds: &SECONDS,
    billing: "Billed to your Google key, $0.40 a second of video",
};

pub fn problem(input: &Input) -> Option<String> {
    let size = input.size.as_deref().unwrap_or(SIZES[0]);
    if !SIZES.contains(&size) {
        let sizes = SIZES.join(" or ");
        return Some(format!("size must be {sizes} (an aspect ratio)."));
    }
    let is_offered = SECONDS.contains(&input.seconds.unwrap_or(SECONDS[0]));
    (!is_offered).then(|| "seconds must be 4, 6, 8.".into())
}

pub fn estimate(input: &Input) -> f64 {
    let seconds = input.seconds.unwrap_or(SECONDS[0]);
    parse(&to_fixed(seconds * DOLLARS_PER_SECOND, 2))
}

pub async fn generate(input: &Input, job: &Job<'_>) -> Result<Generated, String> {
    (job.status)("Asking Veo…");
    let operation = finished(job, start(input, job).await?).await?;
    let video = video_in(&operation, job)?;
    (job.status)("Downloading the video…");
    let response = job.web.fetch(job.service, job.key, video).await?;
    if !response.status().is_success() {
        return Err(refusal(job.service, response, job.key).await);
    }
    let path = with_extension(job.out, "mp4");
    Ok(Generated {
        file: download(job.service, response, path).await?,
        model: ABOUT.model.into(),
        cost: estimate(input),
    })
}

async fn start(input: &Input, job: &Job<'_>) -> Result<Value, String> {
    let path = format!("/v1beta/models/{}:predictLongRunning", ABOUT.model);
    let seconds = input.seconds.unwrap_or(SECONDS[0]) as u32;
    let body = json!({
        "instances": [{ "prompt": input.prompt }],
        "parameters": {
            "aspectRatio": input.size.as_deref().unwrap_or(SIZES[0]),
            "durationSeconds": seconds,
            "resolution": "720p",
        },
    });
    let request = job.web.request(Method::POST, address(job, &path)?)?;
    let request = request
        .header("content-type", "application/json")
        .body(body.to_string());
    (job.sent)();
    let response = job.web.send(job.service, job.key, request).await?;
    read_json(job.service, response, job.key).await
}

fn address(job: &Job<'_>, path: &str) -> Result<Url, String> {
    let url = job.service.base.join(path);
    url.map_err(|_| "Google's reply has no operation to wait for.".into())
}

async fn finished(job: &Job<'_>, mut operation: Value) -> Result<Value, String> {
    let name = operation.get("name").and_then(Value::as_str);
    let is_name = |name: &&str| {
        let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"/_.-".contains(&byte);
        !name.is_empty() && name.bytes().all(is_part)
    };
    let name = name.filter(is_name);
    let name = name.ok_or("Google's reply has no operation to wait for.")?;
    let url = address(job, &format!("/v1beta/{name}"))?;
    let began = Instant::now();
    while operation.get("done") != Some(&Value::Bool(true)) {
        let waited = began.elapsed();
        (job.status)(&format!(
            "Veo is making the video… {} s",
            waited.as_secs_f64().round()
        ));
        if waited > LONGEST_WAIT {
            return Err("Veo didn't finish in 10 minutes.".into());
        }
        tokio::time::sleep(job.look_again).await;
        let request = job.web.request(Method::GET, url.clone())?;
        let response = job.web.send(job.service, job.key, request).await?;
        operation = read_json(job.service, response, job.key).await?;
    }
    Ok(operation)
}

fn video_in(operation: &Value, job: &Job<'_>) -> Result<Url, String> {
    let shown = |text: &str| first_units(&redact(text, job.key), REASON_SHOWN);
    if let Some(error) = operation.get("error").filter(|error| !error.is_null()) {
        let reason = error.get("message").and_then(Value::as_str);
        let reason = shown(reason.unwrap_or("no reason given"));
        return Err(format!("Veo couldn't make it: {reason}"));
    }
    let made = operation.pointer("/response/generateVideoResponse");
    let text = |path: &str| made.and_then(|made| made.pointer(path)?.as_str());
    let Some(video) = text("/generatedSamples/0/video/uri") else {
        return Err(match text("/raiMediaFilteredReasons/0") {
            Some(reason) => format!("Veo didn't make it: {}", shown(reason)),
            None => "Veo's reply has no video in it.".into(),
        });
    };
    Url::parse(video).map_err(|_| "Veo's video link isn't a URL.".into())
}
