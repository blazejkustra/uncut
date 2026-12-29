//! The levels of a file over time, for ducking and for taking noise out.

use std::path::Path;
use std::time::Duration;

use serde_json::Value;
use uncut_core::Envelope;
use uncut_media::Cancel;
use uncut_media::tools::{Hold, Reins, Tools};

use crate::analyzer::Analyzer;
use crate::cache::{Cache, Fingerprint, cached_result};
use crate::job::Job;
use crate::loudness::{LEVEL_RATE, measure_loudness};

/// Nobody waits longer for one file.
const LIMIT: Duration = Duration::from_secs(60);

/// The levels that an analysis has left in the cache. Nothing is analysed.
pub fn cached_envelope(project_folder: &Path, file: &Path) -> Option<Envelope> {
    envelope_in(&cached_result(project_folder, file, Analyzer::Loudness)?)
}

/// The levels from the cache, or measured now and kept there. None when the file can't be measured.
pub fn measured_envelope(
    project_folder: &Path,
    file: &Path,
    tools: &Tools,
    cancel: &Cancel,
) -> Option<Envelope> {
    let cache = Cache::of(project_folder, Fingerprint::of(file).ok()?);
    if let Some(cached) = cache.read(Analyzer::Loudness) {
        return envelope_in(&cached);
    }
    let mut job = Job {
        tools,
        reins: Reins {
            cancel: cancel.clone(),
            hold: Hold::default(),
            limit: LIMIT,
        },
        seconds: None,
        on_progress: &mut |_| {},
    };
    let measured = measure_loudness(file, &mut job);
    let measured = measured.inspect_err(|error| tracing::warn!("no levels of a sound: {error}"));
    let measured = measured.ok()?;
    if let Err(error) = cache.write(Analyzer::Loudness, &measured) {
        tracing::warn!("the levels of a sound couldn't be cached: {error}");
    }
    envelope_in(&measured)
}

/// An empty one for a file without sound.
fn envelope_in(loudness: &Value) -> Option<Envelope> {
    if loudness["hasAudio"] == true {
        Envelope::from_stored(&loudness["envelope"])
    } else {
        Some(Envelope::new(LEVEL_RATE as f64, Vec::new()))
    }
}
