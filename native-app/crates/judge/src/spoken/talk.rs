//! What a case knows of the speech in a media.

use std::sync::Arc;

use anyhow::{Context, Result};
use serde_json::Value;
use uncut_compat::json::number;
use uncut_core::transcript::{Speech, Stretch, Transcribed, Transcript, TranscriptScope};
use uncut_model::CaptionWord;

use crate::plans::Gesture;
use crate::sounds::decode_runs;

pub fn speech(value: &Value) -> Result<Speech> {
    let mut analysis = value.clone();
    analysis["hasAudio"] = true.into();
    let transcript = Transcript::from_analysis(&analysis).context("a transcript")?;
    let envelope = value.get("envelope").map(decode_runs).transpose()?;
    Ok(Speech {
        transcript,
        silences: value.get("silences").and_then(Stretch::list_from),
        envelope: envelope.map(Arc::new),
        is_measured: true,
    })
}

pub fn asked(gesture: &Gesture) -> Result<Speech> {
    speech(&gesture.input["speech"])
}

pub fn transcribed(gesture: &Gesture) -> Result<Transcribed> {
    let media = gesture.input["transcribed"].as_object();
    let media = media.context("speech by media")?.iter();
    media
        .map(|(id, value)| Ok((id.clone(), speech(value)?)))
        .collect()
}

pub fn scope(gesture: &Gesture) -> Option<TranscriptScope> {
    let source = gesture.some_text("source")?;
    gesture.desk.transcript_scope(source)
}

pub fn word(word: &CaptionWord) -> Value {
    let mut fields = serde_json::Map::new();
    fields.insert("text".to_owned(), word.text.as_str().into());
    fields.insert("start".to_owned(), number(word.start));
    fields.insert("end".to_owned(), number(word.end));
    fields.into()
}
