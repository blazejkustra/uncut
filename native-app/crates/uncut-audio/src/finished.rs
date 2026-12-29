use std::collections::HashMap;
use std::sync::Arc;

use uncut_core::Timeline;
use uncut_core::sound::Measured;
use uncut_media::MediaError;
use uncut_model::Id;

use crate::{BLOCK, Block, Level, MasterChain, Meters, Missing, MixEngine, OpenSound};

/// The sound of a project as it is played and written: the mix with its loudness gain, through the
/// limiter, every sample at its own place. The preview and the export read it alike.
pub struct FinishedMix {
    engine: MixEngine,
    master: Option<MasterChain>,
    loudness_db: f64,
    /// Where the project, or the part of it to export, ends. Silence from there on.
    end: Option<u64>,
    /// The next sample to give.
    position: u64,
    /// What the master chain has given beyond it.
    rest: Vec<[f32; 2]>,
    /// Samples the master chain still gives before the one at `position`: its delay.
    late: usize,
}

impl FinishedMix {
    pub fn new(open: OpenSound) -> Self {
        Self {
            engine: MixEngine::new(open),
            master: None,
            loudness_db: 0.0,
            end: None,
            position: 0,
            rest: Vec::with_capacity(BLOCK),
            late: 0,
        }
    }

    /// Goes on at the same place, with a limiter that knows nothing of what came before.
    pub fn set_timeline(&mut self, timeline: Arc<Timeline>, measured: Arc<Measured>) {
        self.master = Some(MasterChain::new(timeline.project()));
        self.engine.set_timeline(timeline, measured);
        self.set_loudness_gain(self.loudness_db);
        self.go_back(self.position);
    }

    /// Heard from the next sample read on.
    pub fn set_loudness_gain(&mut self, db: f64) {
        self.loudness_db = db;
        if let Some(master) = &mut self.master {
            master.set_loudness_gain(db);
        }
    }

    pub fn end_at(&mut self, sample: Option<u64>) {
        self.end = sample;
    }

    /// Samples from the project's start. Every effect begins anew.
    pub fn seek(&mut self, sample: u64) {
        self.engine.seek(sample);
        self.begin_at(sample);
    }

    /// To a sample that was read a moment ago. The effects go on from what they had heard there.
    pub fn go_back(&mut self, sample: u64) {
        self.engine.go_back(sample);
        self.begin_at(sample);
    }

    fn begin_at(&mut self, sample: u64) {
        self.position = sample;
        self.rest.clear();
        if let Some(master) = &mut self.master {
            master.reset();
            self.late = master.delay();
        }
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    pub fn read(&mut self, into: &mut Block) {
        while self.rest.len() < BLOCK {
            let block = self.next_from_master();
            let early = self.late.min(BLOCK);
            self.rest.extend(&block[early..]);
            self.late -= early;
        }
        into.copy_from_slice(&self.rest[..BLOCK]);
        self.rest.drain(..BLOCK);
        self.position += BLOCK as u64;
    }

    fn next_from_master(&mut self) -> Block {
        let mut block = [[0.0; 2]; BLOCK];
        self.read_mix(&mut block);
        if let Some(master) = &mut self.master {
            master.process(&mut block);
        }
        block
    }

    fn read_mix(&mut self, into: &mut Block) {
        let from = self.engine.position();
        self.engine.read(into);
        if let Some(end) = self.end {
            let heard = end.saturating_sub(from).min(BLOCK as u64) as usize;
            into[heard..].fill([0.0; 2]);
        }
    }

    pub fn take_errors(&mut self) -> Vec<(Id, MediaError)> {
        self.engine.take_errors()
    }

    pub fn has_sound(&self) -> bool {
        self.engine.has_sound()
    }

    pub fn missing(&self) -> Vec<Missing> {
        self.engine.missing()
    }

    pub fn meters(&self) -> Meters {
        self.master
            .as_ref()
            .map_or_else(Meters::default, MasterChain::meters)
    }

    pub fn levels(&self) -> &HashMap<Id, Level> {
        self.engine.levels()
    }

    /// Closes the files until the next read.
    pub fn close(&mut self) {
        self.engine.close();
        self.seek(self.position);
    }
}
