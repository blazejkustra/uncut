//! Makes a voice out of a recording the user chose. All of it happens on this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use uncut_analysis::AnalysisError;
use uncut_compat::trouble;
use uncut_media::Cancel;
use uncut_media::tools::{FollowError, Hold, Reins, follow};
use uncut_model::JsonField;
use uncut_protocol::{CloneVoice, VoiceInfo};

use super::catalogue::LANGUAGES;
use super::order::{Order, follow_order};
use super::store::Learned;
use super::{CONSENT, NoVoice, Voices};
use crate::service::ShownProject;

const SHORTEST: f64 = 3.0;
const LONGEST: f64 = 15.0;
const USUAL_LENGTH: f64 = 10.0;
const LONGEST_NAME: usize = 60;
const LONGEST_TRANSCRIPT: usize = 1000;
const RATE: u32 = 24_000;
const TIME_TO_CUT: Duration = Duration::from_secs(120);

/// A request that can be done.
pub(super) struct Recording {
    pub name: String,
    path: PathBuf,
    label: String,
    start: f64,
    seconds: f64,
    language: Option<String>,
    transcript: Option<String>,
}

fn refused<T>(why: impl Into<String>) -> Result<T, NoVoice> {
    Err(NoVoice::Refused(why.into()))
}

impl Recording {
    pub fn check(asked: CloneVoice, open: Option<&ShownProject>) -> Result<Self, NoVoice> {
        if !asked.consent {
            return refused(format!(
                "Cloning a voice needs the user's confirmation: \"{CONSENT}\"."
            ));
        }
        let name = asked.name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() || name.chars().count() > LONGEST_NAME {
            return refused(format!(
                "Give the voice a name (up to {LONGEST_NAME} characters)."
            ));
        }
        let start = asked.start.unwrap_or_default();
        if !start.is_finite() || start < 0.0 {
            return refused("start is the clip's start in seconds, 0 or more.");
        }
        let seconds = asked.seconds.unwrap_or(USUAL_LENGTH);
        if !(SHORTEST..=LONGEST).contains(&seconds) {
            return refused(format!(
                "A voice needs {SHORTEST} to {LONGEST} seconds of clean speech (seconds)."
            ));
        }
        let is_known = |language: &String| LANGUAGES.contains(&language.as_str());
        if !asked.language.as_ref().is_none_or(is_known) {
            return refused(format!("language is one of {}.", LANGUAGES.join(", ")));
        }
        let transcript = asked.transcript.map(|text| text.trim().to_owned());
        let transcript = transcript.filter(|text| !text.is_empty());
        if transcript
            .as_ref()
            .is_some_and(|text| text.chars().count() > LONGEST_TRANSCRIPT)
        {
            return refused(format!(
                "The transcript is over {LONGEST_TRANSCRIPT} characters."
            ));
        }
        let (path, label) = match (asked.path, asked.media) {
            (Some(path), None) => file(path.into())?,
            (None, Some(media)) => media_file(&media, open)?,
            _ => return refused("Pick one clip: a media id or a file's path."),
        };
        Ok(Self {
            name,
            path,
            label,
            start,
            seconds,
            language: asked.language,
            transcript,
        })
    }
}

fn file(path: PathBuf) -> Result<(PathBuf, String), NoVoice> {
    if !path.is_absolute() {
        return refused("path must be an absolute path to an audio or video file.");
    }
    if !path.is_file() {
        return refused(format!("There's no file at {}.", path.display()));
    }
    let label = crate::paths::name_of(&path);
    Ok((path, label))
}

fn media_file(id: &str, open: Option<&ShownProject>) -> Result<(PathBuf, String), NoVoice> {
    let Some(open) = open else {
        return Err(NoVoice::NoProject);
    };
    let media = open.project.media.iter().find(|media| media.id == id);
    let Some(media) = media else {
        return refused(format!("There's no media \"{id}\" in this project."));
    };
    if !["audio", "video"].contains(&media.kind.to_value().as_str().unwrap_or_default()) {
        return refused(format!(
            "{} is a picture: pick a clip with someone speaking.",
            media.name
        ));
    }
    Ok((open.folder.join(&media.path), media.name.clone()))
}

impl Voices {
    pub(super) fn learn(
        &self,
        from: &Recording,
        cancel: &Cancel,
        status: &mut dyn FnMut(String),
    ) -> Result<VoiceInfo, NoVoice> {
        let folder = tempfile::Builder::new().prefix("uncut-voice-").tempdir();
        let folder = folder.map_err(|error| {
            NoVoice::Failed(format!(
                "The clip couldn't be cut: {}.",
                trouble::reason(&error)
            ))
        })?;
        let samples = folder.path().join("clip.f32");
        let sound = folder.path().join("clip.wav");
        status("Cutting the clip…".to_owned());
        self.cut(from, (&samples, &sound), cancel)?;
        let heard = match &from.transcript {
            Some(text) => (text.clone(), None),
            None => self.write_down(&sound, from.language.as_deref(), cancel, status)?,
        };
        let (transcript, language) = heard;
        let language = from.language.clone().or(language);
        let files = self.files.ensure(cancel, status)?;
        status("Learning the voice…".to_owned());
        let out = folder.path().join("voice.json");
        let order = Order::Learn {
            codec: files.codec,
            recording: samples,
            transcript,
            language: language.unwrap_or_else(|| LANGUAGES[0].to_owned()),
            out: out.clone(),
        };
        follow_order((&self.tools, &self.worker), &order, cancel, status)?;
        let learned: Option<Learned> = fs::read(out)
            .ok()
            .and_then(|voice| serde_json::from_slice(&voice).ok());
        let learned =
            learned.ok_or_else(|| NoVoice::Failed("Reverb couldn't learn the voice.".into()))?;
        if cancel.is_cancelled() {
            return Err(NoVoice::Cancelled);
        }
        let source = format!("{} from {} s", from.label, from.start);
        self.store
            .save(learned, &from.name, source)
            .map_err(NoVoice::Failed)
    }

    /// As samples for the model and as a file for whisper.
    fn cut(
        &self,
        from: &Recording,
        (samples, sound): (&Path, &Path),
        cancel: &Cancel,
    ) -> Result<(), NoVoice> {
        let (start, seconds) = (from.start.to_string(), from.seconds.to_string());
        let options = ["-ss", &start, "-t", &seconds];
        let command = self.tools.ffmpeg_measuring(&from.path, &options);
        let mut command = command.map_err(|_| {
            NoVoice::Failed("Cloning a voice needs ffmpeg (brew install ffmpeg).".into())
        })?;
        let mono = ["-map", "0:a:0", "-vn", "-ac", "1", "-ar"];
        command.args(mono).arg(RATE.to_string());
        command.args(["-f", "f32le", "-y"]).arg(samples);
        command.args(mono).arg("16000");
        command.args(["-c:a", "pcm_s16le", "-y"]).arg(sound);
        let reins = Reins {
            cancel: cancel.clone(),
            hold: Hold::default(),
            limit: TIME_TO_CUT,
        };
        let ended = follow(command, &reins, &mut |_| {}, &mut |_| {});
        let ended = ended.map_err(|error| match error {
            FollowError::Cancelled => NoVoice::Cancelled,
            error => NoVoice::Failed(format!("The clip couldn't be cut: {error}.")),
        })?;
        if ended.code != 0 {
            return refused(format!("{} has no sound that can be read.", from.label));
        }
        let length = fs::metadata(samples).map_or(0, |about| about.len());
        let seconds = length as f64 / 4.0 / f64::from(RATE);
        if seconds < SHORTEST {
            return refused(format!(
                "That clip has {seconds:.1} s of sound there; a voice needs at least {SHORTEST} s. Start it earlier."
            ));
        }
        Ok(())
    }

    /// What the clip says, and its language when Reverb speaks it.
    fn write_down(
        &self,
        sound: &Path,
        language: Option<&str>,
        cancel: &Cancel,
        status: &mut dyn FnMut(String),
    ) -> Result<(String, Option<String>), NoVoice> {
        status("Writing down what the clip says…".to_owned());
        let mut on_download = |share: f64| {
            status(format!(
                "Downloading the speech model, {}%",
                (100.0 * share).floor()
            ));
        };
        let heard = self
            .analyses
            .write_down(sound, language, cancel, &mut on_download);
        let (text, language) = heard.map_err(|error| match error {
            AnalysisError::Cancelled => NoVoice::Cancelled,
            AnalysisError::Failed(why) => NoVoice::Failed(format!(
                "Type what the clip says: Uncut couldn't write it down. {why}"
            )),
        })?;
        if text.is_empty() {
            return refused("Nobody speaks in that clip: pick a few seconds of someone talking.");
        }
        let language = language.filter(|language| LANGUAGES.contains(&language.as_str()));
        Ok((text, language))
    }
}
