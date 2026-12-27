//! The model's files, which come with the first voice that is made or used.

use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, TryLockError};
use std::thread;
use std::time::Duration;

use uncut_analysis::models::{Download, DownloadError, PATIENCE, fetch};
use uncut_media::Cancel;

use super::NoVoice;
use super::catalogue::{CODEC_FILE, MODEL, ModelFile, TOKENIZER, files, preset_file};
use super::order::ModelPaths;

const WAIT_STEP: Duration = Duration::from_millis(50);

pub(super) struct VoiceFiles {
    folder: PathBuf,
    /// Another server with the same file names, which says how big they are.
    mirror: Option<String>,
    /// Held by the one that downloads. The next one finds the files.
    turn: Mutex<()>,
}

impl VoiceFiles {
    pub fn new(folder: PathBuf, mirror: Option<String>) -> Self {
        Self {
            folder,
            mirror,
            turn: Mutex::default(),
        }
    }

    pub fn preset(&self, id: &str) -> PathBuf {
        self.folder.join(preset_file(id))
    }

    /// The files, downloaded first when they aren't there. What has come stays when it is
    /// cancelled.
    pub fn ensure(
        &self,
        cancel: &Cancel,
        status: &mut dyn FnMut(String),
    ) -> Result<ModelPaths, NoVoice> {
        let _turn = loop {
            match self.turn.try_lock() {
                Ok(turn) => break turn,
                Err(TryLockError::Poisoned(turn)) => break turn.into_inner(),
                Err(TryLockError::WouldBlock) if cancel.is_cancelled() => {
                    return Err(NoVoice::Cancelled);
                }
                Err(TryLockError::WouldBlock) => {
                    status("Waiting for the voice model's download…".to_owned());
                    thread::sleep(WAIT_STEP);
                }
            }
        };
        let missing: Vec<_> = files().filter(|file| !self.is_there(file)).collect();
        let total: u64 = missing.iter().map(|file| file.expected.bytes).sum();
        let mut before = 0;
        for file in missing {
            let bytes = file.expected.bytes;
            self.download(file, cancel, &mut |received| {
                let share = (before + received) as f64 / total.max(1) as f64;
                status(format!(
                    "Downloading the voice model, {}% of {} MB",
                    (100.0 * share).floor().min(100.0),
                    (total as f64 / 1e6).round().max(1.0)
                ));
            })?;
            before += bytes;
        }
        Ok(ModelPaths {
            model: self.folder.join(MODEL),
            codec: self.folder.join(CODEC_FILE),
            tokenizer: self.folder.join(TOKENIZER),
        })
    }

    fn is_there(&self, file: &ModelFile) -> bool {
        let about = fs::metadata(self.folder.join(&file.file));
        about.is_ok_and(|about| about.is_file() && about.len() > 0)
    }

    fn download(
        &self,
        file: ModelFile,
        cancel: &Cancel,
        on_received: &mut dyn FnMut(u64),
    ) -> Result<(), NoVoice> {
        let (url, expected) = match &self.mirror {
            Some(mirror) => (
                format!("{}/{}", mirror.trim_end_matches('/'), file.file),
                None,
            ),
            None => (file.address, Some(file.expected)),
        };
        let order = Download {
            url,
            file: self.folder.join(&file.file),
            expected,
            patience: PATIENCE,
        };
        fetch(&order, cancel, &mut |received, _| on_received(received)).map_err(|error| match error
        {
            DownloadError::Stopped => NoVoice::Cancelled,
            DownloadError::Failed(why) => {
                NoVoice::Failed(format!("The voice model couldn't be downloaded: {why}"))
            }
        })
    }
}
