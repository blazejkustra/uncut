//! Runs the model by hand: `voice speak MODEL CODEC TOKENIZER VOICE TEXT LANGUAGE OUT [cpu]` and
//! `voice clone CODEC AUDIO TRANSCRIPT LANGUAGE OUT [cpu]`, with raw 32-bit samples as AUDIO.

use std::time::Instant;

use uncut_voice::{ModelFiles, Place, Speaker, VoiceMaker, wav};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let place = match arguments.last().map(String::as_str) {
        Some("cpu") => Place::processor(),
        _ => gpu()?,
    };
    let started = Instant::now();
    match &arguments[..] {
        [
            kind,
            model,
            codec,
            tokenizer,
            voice,
            text,
            language,
            out,
            ..,
        ] if kind == "speak" => {
            let files = ModelFiles {
                model: model.into(),
                codec: codec.into(),
                tokenizer: tokenizer.into(),
            };
            let speaker = Speaker::load(&files, &place, &mut |_| ())?;
            println!("loaded {:?}", started.elapsed());
            let voice = serde_json::from_slice(&std::fs::read(voice)?)?;
            let sound = speaker.speak(text, &voice, language, 0, &mut |_| ())?;
            std::fs::write(out, wav(&sound))?;
        }
        [kind, codec, audio, transcript, language, out, ..] if kind == "clone" => {
            let audio = std::fs::read(audio)?;
            let audio = audio.as_chunks().0.iter();
            let audio: Vec<f32> = audio.map(|value| f32::from_le_bytes(*value)).collect();
            let maker = VoiceMaker::load(codec.as_ref(), &place)?;
            println!("loaded {:?}", started.elapsed());
            let voice = maker.learn(&audio, transcript, language)?;
            std::fs::write(out, serde_json::to_vec(&voice)?)?;
        }
        _ => return Err("see the top of this example".into()),
    }
    println!("done {:?}", started.elapsed());
    Ok(())
}

#[cfg(target_os = "macos")]
fn gpu() -> Result<Place, uncut_voice::VoiceError> {
    Place::gpu()
}

#[cfg(not(target_os = "macos"))]
fn gpu() -> Result<Place, uncut_voice::VoiceError> {
    Ok(Place::processor())
}
