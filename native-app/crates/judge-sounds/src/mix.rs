use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use tempfile::TempDir;
use uncut_audio::{BLOCK, FinishedMix, Missing, OpenSound, RATE};
use uncut_core::{Timeline, duck_curves};
use uncut_media::tools::Tools;
use uncut_media::{MediaAddress, MediaError, MediaFile, SoundSource};
use uncut_model::{Id, Project};

use crate::cases::{Case, text_of};
use crate::faults::Fault;

pub type Sound = Vec<[f32; 2]>;

/// Mixes the cases from media it makes itself.
pub struct Mixer {
    tools: Tools,
    media: TempDir,
}

pub struct Mixed {
    pub sound: Sound,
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
        Ok(Self { tools, media })
    }

    pub fn mix(&self, case: &Case, fault: Option<Fault>) -> Result<Mixed> {
        let mut project = Project::from_file_text(&case.project.to_string())?;
        if let Some(fault) = fault {
            fault.spoil_project(&mut project);
        }
        let timeline = Arc::new(Timeline::new(&Arc::new(project)));
        let ducking = duck_curves(&timeline, &|media| case.envelope(media));
        let mut mix = FinishedMix::new(self.open_media_of(&timeline));
        let frames = timeline.layout().duration;
        let length = frames * f64::from(RATE) / timeline.project().canvas.fps;
        let length = length.round() as usize;
        mix.end_at(Some(length as u64));
        mix.set_loudness_gain(case.loudness_gain_db.unwrap_or(0.0));
        mix.set_timeline(timeline, Arc::new(ducking));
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
        Ok(Mixed { sound, missing })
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
        let media = timeline.project().media.iter();
        let paths: Vec<(Id, _)> = media
            .map(|media| (media.id.clone(), self.media.path().join(&media.path)))
            .collect();
        let tools = self.tools.clone();
        Arc::new(move |id, reversed| {
            if reversed.is_some() {
                return Ok(None);
            }
            let (_, path) = paths
                .iter()
                .find(|(media, _)| media == id)
                .ok_or_else(|| MediaError::NotFound(id.clone()))?;
            open(path, &tools)
        })
    }
}

fn open(path: &Path, tools: &Tools) -> Result<Option<Box<dyn SoundSource>>, MediaError> {
    MediaFile::open(&MediaAddress::File(path.to_owned()), tools)?.sound()
}

fn described(missing: &Missing) -> String {
    match missing {
        Missing::KeptPitch(item) => format!("the kept pitch of {item}"),
        Missing::Reversed(item) => format!("the reversed sound of {item}"),
        Missing::Effect { track, module } => format!("{module} on {track}"),
    }
}
