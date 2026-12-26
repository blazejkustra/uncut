use std::collections::VecDeque;

use uncut_core::sound::Stage;

use crate::effects::Chain;
use crate::{BLOCK, Block, RATE};

/// The effects are remembered as they were every 50 ms, for as long as an edit while playing goes
/// back: what waits for the output, and what the effects are ahead of it.
const MARK_EVERY: u64 = 5 * BLOCK as u64;
const KEPT: u64 = 2 * RATE as u64 / 5;
/// Blocks and what the effects work on begin at the same samples wherever a mix begins.
const GRID: u64 = 4 * Chain::GRID;
const _: () = assert!(GRID.is_multiple_of(BLOCK as u64));

/// A track with effects. It is mixed ahead of the others by as much as its effects are late.
#[derive(Debug, Default)]
pub struct Bus {
    stages: Vec<Stage>,
    now: State,
    /// What the effects gave, up to `now.given`.
    ready: Vec<[f32; 2]>,
    /// The effects as they were, the oldest first.
    marks: VecDeque<State>,
}

#[derive(Clone, Debug, Default)]
struct State {
    chain: Chain,
    /// The samples after the last one that went into the effects, and after the last one that came
    /// out. What comes out first lies before the first that went in, also before the project.
    fed: u64,
    given: i64,
}

impl State {
    /// Far enough before a sample that the effects are settled there.
    fn before(sample: u64, stages: &[Stage]) -> Self {
        let fed = sample.saturating_sub(Chain::memory_of(stages)) / GRID * GRID;
        Self {
            chain: Chain::new(stages),
            fed,
            given: fed as i64 - Chain::delay_of(stages) as i64,
        }
    }
}

impl Bus {
    /// Heard from the next `go_to` on. Effects of the same kinds go on from what they remember.
    pub fn set(&mut self, stages: Vec<Stage>) {
        self.stages = stages;
    }

    pub fn forget(&mut self) {
        self.marks.clear();
    }

    pub fn go_to(&mut self, sample: u64) {
        self.marks.retain(|mark| mark.fed <= sample);
        self.now = self.known_before(sample).unwrap_or_else(|| {
            self.marks.clear();
            State::before(sample, &self.stages)
        });
        self.ready.clear();
    }

    fn known_before(&self, sample: u64) -> Option<State> {
        let nearest = self.marks.back()?;
        let mut state = (nearest.fed + KEPT > sample).then(|| nearest.clone())?;
        state.chain.set(&self.stages).then_some(state)
    }

    /// The first sample of the block to feed next, until all is there that plays before `end`.
    pub fn wants(&self, end: u64) -> Option<u64> {
        (self.now.given < end as i64).then_some(self.now.fed)
    }

    pub fn feed(&mut self, sound: &Block) {
        self.mark();
        let mut sound = sound.to_vec();
        self.now.chain.process(&mut sound);
        self.now.fed += BLOCK as u64;
        self.now.given += sound.len() as i64;
        self.ready.append(&mut sound);
    }

    fn mark(&mut self) {
        let fed = self.now.fed;
        let is_due = |last: &State| last.fed + MARK_EVERY <= fed;
        if self.marks.back().is_none_or(is_due) {
            self.marks.push_back(self.now.clone());
        }
        while self.marks.front().is_some_and(|mark| mark.fed + KEPT < fed) {
            self.marks.pop_front();
        }
    }

    /// The block that begins at a sample. What lies before it is let go.
    pub fn take(&mut self, sample: u64) -> Block {
        let first = self.now.given - self.ready.len() as i64;
        let from = (sample as i64 - first) as usize;
        let mut block = [[0.0; 2]; BLOCK];
        block.copy_from_slice(&self.ready[from..][..BLOCK]);
        self.ready.drain(..from + BLOCK);
        block
    }

    pub fn reduction_db(&self) -> f32 {
        self.now.chain.reduction_db()
    }
}
