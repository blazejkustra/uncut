use std::sync::Arc;

use crate::{AudioClock, Block, HostTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    /// Seek, pause, stop: silent at once, with a 5 ms fade.
    Silence,
    /// Mute, solo, an edit: the old blocks play until the first new one, then crossfade.
    Replace,
}

/// The three ends of the ring between the mix thread, the callback and the player. 200 ms long.
pub fn playout() -> (Feeder, Playout, Arc<AudioClock>) {
    (Feeder {}, Playout {}, Arc::default())
}

/// The end of the mix thread.
#[derive(Debug)]
pub struct Feeder {}

impl Feeder {
    /// Blocks that fit now.
    pub fn room(&self) -> usize {
        0
    }

    /// `sample` is the project position of the block's first sample. False when full.
    pub fn push(&mut self, _sample: u64, _block: &Block) -> bool {
        false
    }

    /// Raises the epoch: every block pushed before is dropped by the callback.
    pub fn cut(&mut self, _kind: Cut) -> u32 {
        0
    }
}

/// The end inside the device's callback. No allocation, lock or log.
#[derive(Debug)]
pub struct Playout {}

impl Playout {
    /// `at` is when the first sample of `out` leaves the callback, without the output's delay.
    pub fn fill(&mut self, out: &mut [[f32; 2]], _at: HostTime) {
        out.fill([0.0; 2]);
    }
}
