//! The levels of sounds that an analysis has measured, for ducking and for taking noise out.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use uncut_analysis::{cached_envelope, measured_envelope};
use uncut_core::Envelope;
use uncut_media::Cancel;
use uncut_media::tools::Tools;

/// What tells that a file is the one it was.
type Stamp = (u64, Option<SystemTime>);

/// Levels are read once for each file. Those that aren't there are looked for again.
#[derive(Default)]
pub(crate) struct Levels {
    known: Mutex<HashMap<PathBuf, (Stamp, Arc<Envelope>)>>,
    /// Measures what isn't there. Without it nothing is analysed.
    measures: Option<Measures>,
}

struct Measures {
    tools: Tools,
    cancel: Cancel,
    /// Files that can't be measured, each tried once.
    failed: Mutex<Vec<PathBuf>>,
}

impl Levels {
    pub fn measuring(tools: Tools, cancel: Cancel) -> Self {
        Self {
            known: Mutex::default(),
            measures: Some(Measures {
                tools,
                cancel,
                failed: Mutex::default(),
            }),
        }
    }

    pub fn of(&self, project_folder: &Path, file: &Path) -> Option<Arc<Envelope>> {
        let stamp = fs::metadata(file).ok()?;
        let stamp = (stamp.len(), stamp.modified().ok());
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, levels)) = known.get(file).filter(|(at, _)| *at == stamp) {
            return Some(Arc::clone(levels));
        }
        let levels = match &self.measures {
            Some(measures) => measures.of(project_folder, file),
            None => cached_envelope(project_folder, file),
        };
        let levels = Arc::new(levels?);
        known.insert(file.to_path_buf(), (stamp, Arc::clone(&levels)));
        Some(levels)
    }
}

impl Measures {
    fn of(&self, project_folder: &Path, file: &Path) -> Option<Envelope> {
        let mut failed = self.failed.lock().unwrap_or_else(PoisonError::into_inner);
        if self.cancel.is_cancelled() || failed.iter().any(|it| it == file) {
            return None;
        }
        let measured = measured_envelope(project_folder, file, &self.tools, &self.cancel);
        if measured.is_none() {
            failed.push(file.to_path_buf());
        }
        measured
    }
}
