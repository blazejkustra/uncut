//! Voiceovers and music from ElevenLabs, with the voices of the user's account.

use reqwest::{Method, RequestBuilder, Response};
use serde_json::{Map, Value, json};
use uncut_compat::text::first_units;
use uncut_compat::trouble;
use uncut_protocol::{GenerateOptions, GeneratorChoice, OptionValue};
use uncut_store::Secret;
use url::Url;

use super::web::{detail_in, download, is_text, read_text, redact};
use super::{Job, NewFile, Service, Web, with_extension};
use crate::generators::of_plugins::shown_choice;

const VOICEOVER: &str = "elevenlabs.voiceover";
const MUSIC: &str = "elevenlabs.music";
const MUSIC_MODEL: &str = "music_v1";
const DEFAULT_MODEL: &str = "eleven_multilingual_v2";
const DEFAULT_VOICE: Voice<'static> = Voice {
    id: "JBFqnCBsd6RMkjVDRZzb",
    name: "George",
};
const DEFAULT_MUSIC_SECONDS: f64 = 30.0;
const OUTPUT: &str = "mp3_44100_128";
const VOICE_ID_LENGTH: usize = 20;
const MOST_PAGES: usize = 3;
const PAGE: &str = "100";
const VOICES_SUGGESTED: usize = 12;
const LARGEST_ANSWER: usize = 12 * 1024 * 1024;
const REASON_SHOWN: usize = 300;

struct Voice<'a> {
    id: &'a str,
    name: &'a str,
}

struct Listed {
    id: String,
    name: String,
    category: Option<String>,
}

/// The plugin `uncut.elevenlabs`, done by Uncut itself.
pub struct ElevenLabs<'a> {
    pub web: &'a Web,
    pub service: &'a Service,
    pub key: &'a Secret,
}

impl ElevenLabs<'_> {
    /// The file, and the model it was made with.
    pub async fn generate(
        &self,
        generator: &str,
        prompt: &str,
        seconds: Option<f64>,
        options: &GenerateOptions,
        job: &Job<'_>,
    ) -> Result<(NewFile, String), String> {
        let (path, body, model) = match generator {
            VOICEOVER => self.voiceover(prompt, options, job).await?,
            MUSIC => music(prompt, seconds, options, job),
            other => return Err(format!("There's no generator {other} here.")),
        };
        let url = self.address(&path)?;
        let request = self.web.request(Method::POST, url)?;
        let request = request
            .header("content-type", "application/json")
            .header("accept", "audio/mpeg")
            .body(body.to_string());
        (job.sent)();
        let response = self.send(request).await?;
        if !response.status().is_success() || is_text(&response) {
            return Err(self.refusal(response).await);
        }
        let file = download(self.service, response, with_extension(job.out, "mp3")).await?;
        Ok((file, model))
    }

    async fn voiceover(
        &self,
        script: &str,
        options: &GenerateOptions,
        job: &Job<'_>,
    ) -> Result<(String, Value, String), String> {
        let (id, name) = self
            .find_voice(choice(options, "voice").unwrap_or_default())
            .await?;
        (job.status)(&format!("{name} is reading the script…"));
        let model = choice(options, "model").unwrap_or(DEFAULT_MODEL);
        let speed = choice(options, "speed").and_then(|speed| speed.parse().ok());
        let mut settings = Map::new();
        let speed: f64 = speed.unwrap_or(1.0);
        settings.insert("speed".into(), plain(speed.clamp(0.7, 1.2)));
        for (option, setting) in [
            ("stability", "stability"),
            ("similarity", "similarity_boost"),
        ] {
            let value = choice(options, option).and_then(|value| value.parse::<f64>().ok());
            if let Some(value) = value.filter(|value| value.is_finite()) {
                settings.insert(setting.into(), plain(value.clamp(0.0, 1.0)));
            }
        }
        let body = json!({ "text": script, "model_id": model, "voice_settings": settings });
        let path = format!("/v1/text-to-speech/{id}?output_format={OUTPUT}");
        Ok((path, body, model.into()))
    }

    /// The voices of the account, for a menu.
    pub async fn voices(&self) -> Result<Vec<GeneratorChoice>, String> {
        let voices = self.list(None).await?;
        let choices = voices.into_iter().map(|voice| {
            let (short, rest) = split_name(&voice.name);
            let rest = rest.map(|rest| format!(", {rest}")).unwrap_or_default();
            let from = voice.category.filter(|category| category != "premade");
            let from = from.map(|from| format!(" ({from})")).unwrap_or_default();
            shown_choice(voice.id, &format!("{short}{rest}{from}"))
        });
        Ok(choices.collect())
    }

    /// By its id, or by its name in any case, with or without the description after it.
    async fn find_voice(&self, wanted: &str) -> Result<(String, String), String> {
        let wanted = wanted.trim();
        if wanted.is_empty() {
            return Ok((DEFAULT_VOICE.id.into(), DEFAULT_VOICE.name.into()));
        }
        let is_id = wanted.len() == VOICE_ID_LENGTH
            && wanted.bytes().all(|byte| byte.is_ascii_alphanumeric());
        let short = split_name(wanted).0;
        let voices = self.list((!is_id).then_some(short)).await?;
        let lower = wanted.to_lowercase();
        let is_same_name = |voice: &&Listed| voice.name.to_lowercase() == lower;
        let is_same_short =
            |voice: &&Listed| split_name(&voice.name).0.to_lowercase() == split_name(&lower).0;
        let by_id = voices.iter().find(|voice| voice.id == wanted);
        let found = by_id
            .or_else(|| voices.iter().find(is_same_name))
            .or_else(|| voices.iter().find(is_same_short));
        if let Some(voice) = found.filter(|voice| is_path_part(&voice.id)) {
            return Ok((voice.id.clone(), split_name(&voice.name).0.into()));
        }
        // A shared voice isn't listed. ElevenLabs says so when it can't be used.
        if is_id {
            return Ok((wanted.into(), "the voice".into()));
        }
        let all = self.list(None).await?;
        let some = all.iter().take(VOICES_SUGGESTED);
        let some: Vec<_> = some.map(|voice| split_name(&voice.name).0).collect();
        let some = match some.is_empty() {
            true => String::new(),
            false => format!(" Some of them: {}.", some.join(", ")),
        };
        let wanted = first_units(wanted, 60);
        Err(format!(
            "There's no voice \"{wanted}\" in your ElevenLabs voices.{some}"
        ))
    }

    async fn list(&self, search: Option<&str>) -> Result<Vec<Listed>, String> {
        let mut voices = Vec::new();
        let mut next: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let mut url = self.address("/v2/voices")?;
            url.query_pairs_mut()
                .append_pair("page_size", PAGE)
                .extend_pairs(search.map(|search| ("search", search)))
                .extend_pairs(next.as_ref().map(|next| ("next_page_token", next)));
            let response = self.send(self.web.request(Method::GET, url)?).await?;
            if !response.status().is_success() {
                return Err(self.refusal(response).await);
            }
            let answer = read_text(self.service, response, LARGEST_ANSWER, "over 12 MB").await?;
            let answer: Value = serde_json::from_str(&answer)
                .map_err(|_| "ElevenLabs answered with something that isn't JSON.")?;
            let page = answer.get("voices").and_then(Value::as_array);
            voices.extend(page.into_iter().flatten().filter_map(read_voice));
            let token = answer.get("next_page_token").and_then(Value::as_str);
            let has_more = answer.get("has_more") == Some(&Value::Bool(true));
            next = token.filter(|_| has_more).map(str::to_string);
            if next.is_none() {
                break;
            }
        }
        Ok(voices)
    }

    fn address(&self, path: &str) -> Result<Url, String> {
        let url = self.service.base.join(path);
        url.map_err(|error| error.to_string())
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response, String> {
        self.web.send(self.service, self.key, request).await
    }

    async fn refusal(&self, response: Response) -> String {
        let status = response.status();
        let text = read_text(self.service, response, LARGEST_ANSWER, "over 12 MB").await;
        let text = redact(&text.unwrap_or_default(), self.key);
        let detail = match serde_json::from_str::<Value>(&text) {
            Ok(answer) => {
                let message = || answer.get("message")?.as_str().map(str::to_string);
                detail_in(&answer).or_else(message).unwrap_or_default()
            }
            Err(_) => text.trim().lines().next().unwrap_or_default().to_string(),
        };
        let detail = first_units(&detail, REASON_SHOWN);
        let detail = detail
            .trim()
            .trim_end_matches(|one: char| one == '.' || one.is_whitespace());
        let detail = match detail {
            "" => String::new(),
            detail => format!(": {detail}"),
        };
        match status.as_u16() {
            401 => {
                format!("ElevenLabs didn't accept your key{detail}. Check it in Settings › Keys.")
            }
            402 | 403 => {
                format!("ElevenLabs refused it for your plan{detail}.")
            }
            429 => format!("ElevenLabs says too many requests or no credits left{detail}."),
            200..300 => "ElevenLabs answered with text instead of audio.".into(),
            status if detail.is_empty() => format!("ElevenLabs {}.", trouble::answered(status)),
            _ => format!("ElevenLabs refused the request{detail}."),
        }
    }
}

fn music(
    prompt: &str,
    seconds: Option<f64>,
    options: &GenerateOptions,
    job: &Job<'_>,
) -> (String, Value, String) {
    (job.status)("ElevenLabs is composing…");
    let seconds = seconds.unwrap_or(DEFAULT_MUSIC_SECONDS);
    let body = json!({
        "prompt": prompt,
        "music_length_ms": (seconds * 1000.0).round() as u64,
        "model_id": MUSIC_MODEL,
        "force_instrumental": options.get("instrumental") == Some(&OptionValue::Toggle(true)),
    });
    let path = format!("/v1/music?output_format={OUTPUT}");
    (path, body, MUSIC_MODEL.into())
}

fn choice<'a>(options: &'a GenerateOptions, id: &str) -> Option<&'a str> {
    match options.get(id)? {
        OptionValue::Choice(value) => Some(value),
        OptionValue::Toggle(_) => None,
    }
}

fn plain(value: f64) -> Value {
    uncut_compat::json::number(value)
}

fn read_voice(voice: &Value) -> Option<Listed> {
    let text = |key: &str| voice.get(key)?.as_str().map(str::to_string);
    Some(Listed {
        id: text("voice_id")?,
        name: text("name")?,
        category: text("category").filter(|category| !category.is_empty()),
    })
}

/// "George - Warm, Captivating Storyteller" is George.
fn split_name(name: &str) -> (&str, Option<&str>) {
    match name.split_once(" - ") {
        Some((short, rest)) => (
            short.trim(),
            Some(rest.trim()).filter(|rest| !rest.is_empty()),
        ),
        None => (name.trim(), None),
    }
}

/// An id goes into an address, so it can't be anything.
fn is_path_part(id: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_';
    !id.is_empty() && id.bytes().all(is_part)
}
