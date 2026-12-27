//! The cloned voices: a file for each in the data folder, with the user's consent in it.

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use uncut_compat::trouble;
use uncut_protocol::VoiceInfo;
use uncut_store::{iso_now, write_atomic};
use uuid::Uuid;

use super::CONSENT;
use super::catalogue::{LANGUAGES, PRESETS};

const FRAMES_PER_SECOND: f64 = 25.0;

/// What the model learns of a recording.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Learned {
    pub language: String,
    pub transcript: String,
    pub frames: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    speech_frames: Option<usize>,
    codes: Vec<u32>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Saved {
    id: String,
    name: String,
    #[serde(flatten)]
    learned: Learned,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    created_at: String,
    consent: Consent,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct Consent {
    text: String,
    at: String,
}

impl Saved {
    fn info(self) -> VoiceInfo {
        let seconds = self.learned.frames as f64 / FRAMES_PER_SECOND;
        VoiceInfo {
            id: self.id,
            name: self.name,
            language: self.learned.language,
            preset: false,
            transcript: Some(self.learned.transcript),
            seconds: Some(seconds),
            source: self.source,
            created_at: Some(self.created_at),
        }
    }
}

pub(super) struct VoiceStore {
    folder: PathBuf,
}

impl VoiceStore {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn path(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.json"))
    }

    /// Reverb's own, then the cloned ones, the oldest first. A file that is no voice is left out.
    pub fn list(&self) -> Vec<VoiceInfo> {
        let presets = PRESETS.iter().map(|preset| VoiceInfo {
            id: preset.id.to_owned(),
            name: preset.name.to_owned(),
            language: preset.language.to_owned(),
            preset: true,
            transcript: None,
            seconds: None,
            source: None,
            created_at: None,
        });
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        let read = files.filter_map(|file| {
            let path = file.path();
            let saved: Saved = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
            let is_voice = self.path(&saved.id) == path
                && LANGUAGES.contains(&saved.learned.language.as_str());
            is_voice.then(|| saved.info())
        });
        let mut cloned: Vec<_> = read.collect();
        cloned.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        presets.chain(cloned).collect()
    }

    /// By its id, or else by its name.
    pub fn find(&self, wanted: &str) -> Option<VoiceInfo> {
        let wanted = wanted.trim().to_lowercase();
        let mut voices = self.list();
        let by_id = voices
            .iter()
            .position(|voice| voice.id.to_lowercase() == wanted);
        let by_name = || {
            voices
                .iter()
                .position(|voice| voice.name.to_lowercase() == wanted)
        };
        let found = by_id.or_else(by_name)?;
        Some(voices.swap_remove(found))
    }

    pub fn save(&self, learned: Learned, name: &str, source: String) -> Result<VoiceInfo, String> {
        let now = iso_now();
        let id = Uuid::new_v4().simple().to_string();
        let saved = Saved {
            id: format!("voice-{}", &id[..8]),
            name: name.to_owned(),
            learned,
            source: Some(source),
            created_at: now.clone(),
            consent: Consent {
                text: CONSENT.to_owned(),
                at: now,
            },
        };
        let text = serde_json::to_string(&saved).map_err(|error| error.to_string())?;
        fs::create_dir_all(&self.folder)
            .and_then(|()| write_atomic(&self.path(&saved.id), &text))
            .map_err(|error| {
                format!("The voice couldn't be saved: {}.", trouble::reason(&error))
            })?;
        Ok(saved.info())
    }

    /// Whether there was such a cloned voice.
    pub fn remove(&self, id: &str) -> Result<bool, String> {
        let is_cloned = |voice: &VoiceInfo| !voice.preset && voice.id == id;
        if !self.list().iter().any(is_cloned) {
            return Ok(false);
        }
        let removed = fs::remove_file(self.path(id));
        removed.map_err(|error| {
            format!(
                "The voice couldn't be removed: {}.",
                trouble::reason(&error)
            )
        })?;
        Ok(true)
    }
}
