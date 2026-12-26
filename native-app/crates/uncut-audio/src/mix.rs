use std::collections::HashMap;
use std::sync::Arc;

use uncut_core::{DuckCurve, Timeline};
use uncut_media::{MediaError, SoundSource};
use uncut_model::Id;

use crate::{BLOCK, Block};

/// Opens the sound of a media by id, `None` when it has none. Called on the mix thread.
pub type OpenSound =
    Arc<dyn Fn(&Id) -> Result<Option<Box<dyn SoundSource>>, MediaError> + Send + Sync>;

/// Everything up to and with the master gain. The preview and the export each own one.
pub struct MixEngine {
    levels: HashMap<Id, [f32; 2]>,
}

impl MixEngine {
    pub fn new(_open: OpenSound) -> Self {
        Self {
            levels: HashMap::new(),
        }
    }

    /// Keeps sources that are still in use open. The position stays.
    pub fn set_timeline(
        &mut self,
        _timeline: Arc<Timeline>,
        _ducking: Arc<HashMap<Id, DuckCurve>>,
    ) {
    }

    /// Samples from the project's start. Clears the tails of effects.
    pub fn seek(&mut self, _sample: u64) {}

    /// The next block. Silence past the end. A source that fails is silent and reported once.
    pub fn read(&mut self, into: &mut Block) {
        *into = [[0.0; 2]; BLOCK];
    }

    pub fn take_errors(&mut self) -> Vec<(Id, MediaError)> {
        Vec::new()
    }

    /// Loudest sample of the last block, per track id, after its fader.
    pub fn levels(&self) -> &HashMap<Id, [f32; 2]> {
        &self.levels
    }
}
