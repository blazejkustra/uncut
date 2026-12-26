use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use tempfile::TempDir;
use uncut_audio::{BLOCK, FinishedMix, LoudnessGain, Missing, OpenSound, RATE, loudness_gain};
use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_core::source::ReversedRange;
use uncut_media::tools::Tools;
use uncut_media::{Cancel, MediaAddress, MediaError, MediaFile, SoundSource};
use uncut_model::Project;

use crate::cases::{Case, text_of};
use crate::faults::Fault;

pub type Sound = Vec<[f32; 2]>;

/// Mixes the cases from media it makes itself.
pub struct Mixer {
    tools: Tools,
    media: Arc<TempDir>,
}

pub struct Mixed {
    pub sound: Sound,
    /// For a case with a loudness target.
    pub gain: Option<LoudnessGain>,
    /// What the project asks for and the engine leaves out.
    pub missing: Vec<String>,
}

#[derive(Deserialize)]
struct Recipe {
    file: String,
    arguments: Vec<String>,
}

impl Mixer {
    pub fn new(recipes: &Path) -> Result<Self> {
        let tools = Tools::from_environment();
        let media = tempfile::tempdir()?;
        let recipes: Vec<Recipe> = serde_json::from_str(&text_of(recipes)?)?;
        for Recipe { file, arguments } in recipes {
            let made = Command::new(tools.ffmpeg()?)
                .args(["-v", "error", "-nostdin", "-filter_threads", "2"])
                .args(arguments)
                .arg(media.path().join(&file))
                .status()?;
            ensure!(made.success(), "ffmpeg didn't make {file}");
        }
        Ok(Self {
            tools,
            media: Arc::new(media),
        })
    }

    pub fn mix(&self, case: &Case, fault: Option<Fault>) -> Result<Mixed> {
        let mut project = Project::from_file_text(&case.project.to_string())?;
        if let Some(fault) = fault {
            fault.spoil_project(&mut project);
        }
        let timeline = Arc::new(Timeline::new(&Arc::new(project)));
        let measured = Arc::new(Measured::of(&timeline, &|media| case.envelope(media)));
        let open = self.open_media_of(&timeline);
        let frames = timeline.layout().duration;
        let length = frames * f64::from(RATE) / timeline.project().canvas.fps;
        let length = length.round() as usize;
        let gain = match case.target_lufs {
            Some(target) => {
                let (open, measured) = (Arc::clone(&open), Arc::clone(&measured));
                let never = Cancel::default();
                loudness_gain(open, &timeline, measured, length as u64, target, &never)?
            }
            None => None,
        };
        let mut mix = FinishedMix::new(open);
        mix.end_at(Some(length as u64));
        mix.set_loudness_gain(gain.map_or(0.0, |gain| gain.gain_db));
        mix.set_timeline(timeline, measured);
        let mut sound = Sound::with_capacity(length + BLOCK);
        let mut block = [[0.0; 2]; BLOCK];
        while sound.len() < length {
            mix.read(&mut block);
            sound.extend(block);
        }
        if let Some((media, error)) = mix.take_errors().first() {
            bail!("{media}: {error}");
        }
        sound.truncate(length);
        if let Some(fault) = fault {
            fault.spoil_sound(&mut sound);
        }
        let missing = mix.missing().iter().map(described).collect();
        Ok(Mixed {
            sound,
            gain,
            missing,
        })
    }

    /// A stereo file at 48 kHz.
    pub fn decode(&self, path: &Path) -> Result<Sound> {
        let mut source = open(path, &self.tools)?.context("no sound")?;
        let info = source.info();
        ensure!((info.rate, info.channels) == (RATE, 2), "another format");
        let mut samples = vec![0.0; info.samples as usize * 2];
        let count = source.read(0, &mut samples)?;
        ensure!(count as u64 == info.samples, "it ends early");
        Ok(samples.as_chunks().0.to_vec())
    }

    fn open_media_of(&self, timeline: &Timeline) -> OpenSound {
        let project = Arc::clone(timeline.project());
        let (tools, folder) = (self.tools.clone(), Arc::clone(&self.media));
        Arc::new(move |id, reversed| {
            let mut media = project.media.iter();
            let media = media.find(|media| media.id == *id);
            let media = media.ok_or_else(|| MediaError::NotFound(id.clone()))?;
            let path = folder.path().join(&media.path);
            match reversed {
                Some(part) => open(&backwards(&path, part, project.canvas.fps, &tools)?, &tools),
                None => open(&path, &tools),
            }
        })
    }
}

/// The backwards copy of a part of a sound, made as the TypeScript app makes it but not encoded.
fn backwards(
    path: &Path,
    part: ReversedRange,
    fps: f64,
    tools: &Tools,
) -> Result<PathBuf, MediaError> {
    let ReversedRange { from, to } = part;
    let copy = path.with_extension(format!("{from}-{to}.wav"));
    if copy.exists() {
        return Ok(copy);
    }
    let (start, length) = (from / fps, (to - from) / fps);
    let filter = format!(
        "aresample=48000,aformat=channel_layouts=stereo,apad=whole_dur={length},atrim=duration={length},areverse"
    );
    let made = Command::new(tools.ffmpeg()?)
        .args(["-v", "error", "-nostdin", "-filter_threads", "2"])
        .args(["-ss", &start.to_string(), "-t", &length.to_string(), "-i"])
        .arg(path)
        .args(["-af", &filter, "-c:a", "pcm_s16le"])
        .arg(&copy)
        .status()?;
    if made.success() {
        Ok(copy)
    } else {
        Err(MediaError::Unreadable(format!(
            "ffmpeg didn't make {}",
            copy.display()
        )))
    }
}

fn open(path: &Path, tools: &Tools) -> Result<Option<Box<dyn SoundSource>>, MediaError> {
    MediaFile::open(&MediaAddress::File(path.to_owned()), tools)?.sound()
}

fn described(Missing::Reversed(item): &Missing) -> String {
    format!("the reversed sound of {item}")
}
