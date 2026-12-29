//! The process with the model.

use std::io::{self, Write};
use std::process::{self, ExitCode};
use std::time::Duration;
use std::{env, fs, thread};

use rustix::process::getppid;
use uncut_voice::{ModelFiles, Place, SAMPLE_RATE, Speaker, VoiceError, VoiceMaker, wav};

use super::order::{ARGUMENT, Order, Told};

const PARENT_CHECK: Duration = Duration::from_millis(500);

/// Does the work when this process was started for it, and gives its exit code.
pub(crate) fn run_as_voice_worker() -> Option<ExitCode> {
    let mut arguments = env::args_os().skip(1);
    if arguments.next()? != ARGUMENT {
        return None;
    }
    let order = arguments.next().and_then(|order| order.into_string().ok());
    let Some(order) = order.and_then(|order| serde_json::from_str(&order).ok()) else {
        eprintln!("[uncut] {ARGUMENT} is for Uncut itself: it reads what another Uncut asks for");
        return Some(ExitCode::FAILURE);
    };
    end_with_the_parent();
    Some(match work(&order) {
        Ok(seconds) => {
            tell(&Told::Done(seconds));
            ExitCode::SUCCESS
        }
        Err(error) => {
            tell(&Told::Failed(in_words(error)));
            ExitCode::FAILURE
        }
    })
}

fn in_words(error: VoiceError) -> String {
    eprintln!("[uncut] {error}");
    match error {
        VoiceError::Refused(sentence) => sentence,
        VoiceError::Model(_) => {
            "The voice model stopped before it was done. Try again, with less text if it stops again."
                .into()
        }
        VoiceError::File(_) | VoiceError::Unusable(_) => {
            "The voice model on this Mac can't be read. Try again.".into()
        }
    }
}

fn end_with_the_parent() {
    let parent = getppid();
    thread::spawn(move || {
        while getppid() == parent {
            thread::sleep(PARENT_CHECK);
        }
        process::exit(1);
    });
}

fn work(order: &Order) -> Result<f64, VoiceError> {
    match order {
        Order::Speak {
            files,
            voice,
            text,
            language,
            out,
        } => {
            let files = ModelFiles {
                model: files.model.clone(),
                codec: files.codec.clone(),
                tokenizer: files.tokenizer.clone(),
            };
            let voice = serde_json::from_slice(&fs::read(voice)?);
            let voice = voice.map_err(|_| {
                VoiceError::Refused("That voice's file is damaged. Clone the voice again.".into())
            })?;
            let speaker = Speaker::load(&files, &Place::gpu()?, &mut |share| {
                tell(&Told::Loading(share));
            })?;
            tell(&Told::Reading(0.0));
            let sound = speaker.speak(text, &voice, language, 0, &mut |share| {
                tell(&Told::Reading(share));
            })?;
            fs::write(out, wav(&sound))?;
            Ok(sound.len() as f64 / f64::from(SAMPLE_RATE))
        }
        Order::Learn {
            codec,
            recording,
            transcript,
            language,
            out,
        } => {
            let bytes = fs::read(recording)?;
            let samples = bytes.as_chunks().0.iter();
            let samples: Vec<f32> = samples.map(|value| f32::from_le_bytes(*value)).collect();
            let maker = VoiceMaker::load(codec, &Place::gpu()?)?;
            let voice = maker.learn(&samples, transcript, language)?;
            fs::write(out, serde_json::to_vec(&voice).map_err(io::Error::other)?)?;
            Ok(samples.len() as f64 / f64::from(SAMPLE_RATE))
        }
    }
}

/// Nobody may be left to hear it.
fn tell(told: &Told) {
    if let Ok(line) = serde_json::to_string(told) {
        let _ = writeln!(io::stdout(), "{line}");
    }
}
