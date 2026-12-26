use rtrb::Consumer;

use crate::{BLOCK, Block};

#[derive(Clone, Copy, Debug)]
pub struct Queued {
    pub epoch: u32,
    /// The project position of the block's first sample.
    pub sample: u64,
    pub block: Block,
}

/// The samples of the ring in a row, for as long as they belong to one mix.
#[derive(Debug)]
pub struct Stream {
    blocks: Consumer<Queued>,
    /// What plays. None in silence.
    epoch: Option<u32>,
    /// The next sample of the project.
    position: u64,
}

impl Stream {
    pub fn new(blocks: Consumer<Queued>) -> Self {
        Self {
            blocks,
            epoch: None,
            position: 0,
        }
    }

    pub fn epoch(&self) -> Option<u32> {
        self.epoch
    }

    pub fn position(&self) -> u64 {
        self.position
    }

    /// Begins with the first block, when `count` samples are there.
    pub fn start(&mut self, count: usize) -> bool {
        let Ok(first) = self.blocks.peek() else {
            return false;
        };
        let (epoch, sample) = (first.epoch, first.sample);
        let blocks = self.blocks.slots();
        if blocks * BLOCK < count {
            return false;
        }
        self.epoch = Some(epoch);
        self.position = sample;
        true
    }

    pub fn stop(&mut self) {
        self.epoch = None;
    }

    /// Fills `out` as far as the mix that plays goes, and gives how far that is.
    pub fn take(&mut self, out: &mut [[f32; 2]]) -> usize {
        let mut taken = 0;
        while taken < out.len()
            && let Ok(first) = self.blocks.peek()
        {
            let end = first.sample + BLOCK as u64;
            let is_next = (first.sample..end).contains(&self.position);
            if Some(first.epoch) != self.epoch || !is_next {
                break;
            }
            let sound = &first.block[(self.position - first.sample) as usize..];
            let count = sound.len().min(out.len() - taken);
            out[taken..taken + count].copy_from_slice(&sound[..count]);
            taken += count;
            self.position += count as u64;
            if self.position == end {
                self.drop_first();
            }
        }
        taken
    }

    /// The epoch of the last block in the ring, if it is newer than what plays and its blocks go
    /// on for `count` samples from here.
    pub fn newer_epoch(&mut self, count: usize) -> Option<u32> {
        let playing = self.epoch?;
        let here = self.position;
        let waiting = self.blocks.slots();
        let chunk = self.blocks.read_chunk(waiting).ok()?;
        let (one, two) = chunk.as_slices();
        let last = two.last().or(one.last())?;
        let mut newest = one.iter().chain(two).filter(|it| it.epoch == last.epoch);
        let goes_on_from = newest.next()?.sample.max(here);
        let is_enough = last.sample + BLOCK as u64 >= goes_on_from + count as u64;
        (last.epoch > playing && is_enough).then_some(last.epoch)
    }

    /// Goes on with another mix at `here`, or where that begins if it's later.
    pub fn go_over_to(&mut self, epoch: u32, here: u64) {
        self.drop_older_than(epoch);
        while self
            .blocks
            .peek()
            .is_ok_and(|first| first.sample + BLOCK as u64 <= here)
        {
            self.drop_first();
        }
        if let Ok(first) = self.blocks.peek() {
            self.position = first.sample.max(here);
            self.epoch = Some(epoch);
        }
    }

    pub fn drop_older_than(&mut self, epoch: u32) {
        while self.blocks.peek().is_ok_and(|first| first.epoch < epoch) {
            self.drop_first();
        }
    }

    fn drop_first(&mut self) {
        if let Ok(chunk) = self.blocks.read_chunk(1) {
            chunk.commit_all();
        }
    }
}
