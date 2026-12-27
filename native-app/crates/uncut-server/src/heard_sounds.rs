//! The files of the library's sounds, for the window of this process to play before one is used.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use tempfile::NamedTempFile;
use tokio::runtime::Handle;
use uncut_compat::trouble;
use uncut_core::library::BundledSound;

use crate::sounds::{self, Sounds};

/// A preview is listened to. A file longer than this isn't fetched whole.
const LONGEST: u64 = 50 * 1024 * 1024;
/// Those heard last stay on the disk until the service ends.
const MOST_KEPT: usize = 16;
const GONE: &str = "That sound isn't there any more. Search for it again.";

#[derive(Clone)]
pub struct HeardSounds {
    sounds: Arc<Sounds>,
    runtime: Handle,
    kept: Arc<Mutex<VecDeque<(String, NamedTempFile)>>>,
}

impl HeardSounds {
    pub(crate) fn new(sounds: Arc<Sounds>, runtime: Handle) -> Self {
        Self {
            sounds,
            runtime,
            kept: Arc::default(),
        }
    }

    /// Where a sound can be read, by its id in the library. Fetches one from the internet, which
    /// blocks until all of it is here.
    pub fn file(&self, id: &str) -> Result<PathBuf, String> {
        if let Some(folder_id) = id.strip_prefix("folder:") {
            let file = self.sounds.file_of(folder_id);
            return file.ok_or_else(|| GONE.to_string());
        }
        if let Some(path) = self.kept(id) {
            return Ok(path);
        }
        let file = match id.strip_prefix("sfx:") {
            Some(name) => bundled(name)?,
            None => self.runtime.block_on(self.fetched(id))?,
        };
        Ok(self.keep(id, file))
    }

    fn kept(&self, id: &str) -> Option<PathBuf> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, file) = kept.iter().find(|(kept, _)| kept == id)?;
        Some(file.path().to_path_buf())
    }

    fn keep(&self, id: &str, file: NamedTempFile) -> PathBuf {
        let path = file.path().to_path_buf();
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.push_back((id.to_string(), file));
        if kept.len() > MOST_KEPT {
            kept.pop_front();
        }
        path
    }

    async fn fetched(&self, id: &str) -> Result<NamedTempFile, String> {
        let asked = self.sounds.preview(id, None).await;
        let why = |reason: String| format!("The sound couldn't be loaded: {reason}.");
        let mut answer = asked.ok_or(GONE)?.map_err(why)?;
        if !answer.status().is_success() {
            return Err(why(format!(
                "its server {}",
                trouble::answered(answer.status().as_u16())
            )));
        }
        let mut file = NamedTempFile::new().map_err(|error| why(trouble::reason(&error)))?;
        let mut size = 0;
        let within = self.sounds.download_within();
        let copying = async {
            while let Some(piece) = answer.chunk().await.map_err(|_| "it broke off")? {
                size += piece.len() as u64;
                if size > LONGEST {
                    return Err("it is too long to be heard here".to_string());
                }
                file.write_all(&piece)
                    .map_err(|error| trouble::reason(&error))?;
            }
            Ok(())
        };
        let copied = tokio::time::timeout(within, copying).await;
        let copied = copied.unwrap_or_else(|_| Err("it took too long".to_string()));
        copied.map_err(why)?;
        Ok(file)
    }
}

fn bundled(name: &str) -> Result<NamedTempFile, String> {
    let sound = BundledSound::named(name).ok_or(GONE)?;
    let bytes = sounds::effect_file(&sound.file).ok_or(GONE)?;
    let written = NamedTempFile::new().and_then(|mut file| {
        file.write_all(&bytes)?;
        Ok(file)
    });
    written.map_err(|error| {
        format!(
            "The sound couldn't be written: {}.",
            trouble::reason(&error)
        )
    })
}
