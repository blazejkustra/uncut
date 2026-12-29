//! `voice_list` and `voice_clone`: the voices of the offline voiceover.

use serde_json::{Value, json};
use uncut_protocol::{CloneVoice, VoiceInfo};

use super::arguments::{text, words};
use super::modules::NOT_HERE;
use super::{Call, ToolAnswer};
use crate::js::head;
use crate::team::{Asks, Patience, Verdict};

const VOICEOVER: &str = "generate.reverb.voiceover";
const CONSENT: &str = "I have the right to use this voice.";
const LONGEST_NAME: usize = 60;

pub async fn list(call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().generators.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let voices = match host.voices().await {
        Ok(voices) => voices,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    ToolAnswer::value(&json!({
        "generator": VOICEOVER,
        "voices": voices.iter().map(row).collect::<Value>(),
        "next": format!("generate_media {VOICEOVER} with the script as prompt and options {{voice: id}}; it runs on this Mac with no key."),
    }))
}

fn row(voice: &VoiceInfo) -> Value {
    let mut row = json!({ "id": voice.id, "name": voice.name, "language": voice.language });
    match &voice.transcript {
        Some(transcript) => row["transcript"] = transcript.as_str().into(),
        None => row["preset"] = true.into(),
    }
    row
}

/// The user confirms on a card, which the agent can't.
pub async fn clone(call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().generators.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let arguments = &call.arguments;
    let id = text(arguments, "media").unwrap_or_default();
    let media = call.view.project.media.iter().find(|media| media.id == id);
    let Some(media) = media else {
        return ToolAnswer::refused(format!("There's no media \"{id}\" in this project."));
    };
    let Some(name) = words(arguments, "name") else {
        return ToolAnswer::refused("Give the voice a name.");
    };
    let name = head(name, LONGEST_NAME);
    let card = format!("Clone the voice in {} as \"{name}\". {CONSENT}", media.name);
    let (asks, patience) = (Asks::Voice, Patience::Approval);
    let answer = call.caller.ask(asks, &card, patience, |_| {}).await;
    let message = match answer.map(|answer| answer.verdict) {
        Ok(Verdict::Allowed) => None,
        Err(why) => Some(why),
        Ok(Verdict::Refused) => Some(
            "The user didn't confirm they have the right to use this voice. Nothing was cloned."
                .to_string(),
        ),
        Ok(Verdict::TimedOut | Verdict::Stopped) => {
            Some("Nothing was cloned: nobody confirmed the card.".to_string())
        }
    };
    if let Some(message) = message {
        return ToolAnswer::refused_with(&json!({ "cloned": false, "message": message }));
    }
    let number = |name: &str| arguments.get(name).and_then(Value::as_f64);
    let asked = CloneVoice {
        media: Some(media.id.to_string()),
        path: None,
        start: number("start"),
        seconds: number("seconds"),
        name: name.to_string(),
        language: text(arguments, "language").map(str::to_owned),
        transcript: text(arguments, "transcript").map(str::to_owned),
        consent: true,
    };
    let cloned = host.clone_voice(asked, call.caller.work().clone()).await;
    let voice = match cloned {
        Ok(voice) => voice,
        Err(refusal) => {
            return ToolAnswer::refused(format!("Nothing was cloned: {}", refusal.message));
        }
    };
    ToolAnswer::value(&json!({
        "voice": {
            "id": voice.id,
            "name": voice.name,
            "language": voice.language,
            "transcript": voice.transcript,
        },
        "next": format!("generate_media {VOICEOVER} with options {{voice: \"{}\"}}.", voice.id),
    }))
}
