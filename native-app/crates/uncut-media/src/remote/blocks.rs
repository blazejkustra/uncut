use std::sync::Arc;

pub const SIZE: usize = 512 * 1024;
/// 32 MB.
const MOST: usize = 64;
/// How many are fetched at once when a file is read on and on.
const AHEAD: u64 = 4;

/// The parts of a file that were read last.
#[derive(Default)]
pub struct Blocks {
    /// The one used last is at the end.
    kept: Vec<(u64, Arc<[u8]>)>,
}

impl Blocks {
    pub fn get(&mut self, number: u64) -> Option<Arc<[u8]>> {
        let at = self.kept.iter().position(|(kept, _)| *kept == number)?;
        let block = self.kept.remove(at);
        let bytes = Arc::clone(&block.1);
        self.kept.push(block);
        Some(bytes)
    }

    pub fn put(&mut self, number: u64, bytes: Vec<u8>) {
        self.kept.retain(|(kept, _)| *kept != number);
        if self.kept.len() == MOST {
            self.kept.remove(0);
        }
        self.kept.push((number, bytes.into()));
    }

    /// Several in a row when the one before was read.
    pub fn worth_fetching(&self, number: u64) -> u64 {
        let reads_on = number > 0 && self.kept.iter().any(|(kept, _)| *kept == number - 1);
        if reads_on { AHEAD } else { 1 }
    }
}
