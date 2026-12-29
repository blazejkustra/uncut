use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};

use uncut_media::Cancel;

use super::MixBlocks;
use crate::{BLOCK, Block, MixEngine};

/// Blocks in a buffer, 40 ms.
const BUFFERED: usize = 4 * size_of::<Block>();

/// A mix in a temporary file, so that it is made once and measured as often as needed. The file is
/// gone with it.
pub struct KeptMix {
    file: BufReader<File>,
    /// The first error of reading. What comes after it counts as the end.
    error: Option<io::Error>,
}

impl KeptMix {
    /// Of the first `length` samples. Stops early when it is cancelled.
    pub fn of(mix: &mut MixEngine, length: u64, cancel: &Cancel) -> io::Result<Self> {
        let mut file = BufWriter::with_capacity(BUFFERED, tempfile::tempfile()?);
        let mut block = [[0.0; 2]; BLOCK];
        mix.seek(0);
        while mix.position() < length && !cancel.is_cancelled() {
            let left = (length - mix.position()).min(BLOCK as u64) as usize;
            mix.read(&mut block);
            block[left..].fill([0.0; 2]);
            write(&mut file, &block)?;
        }
        Ok(Self {
            file: BufReader::with_capacity(BUFFERED, file.into_inner()?),
            error: None,
        })
    }

    pub fn into_result(self) -> io::Result<()> {
        self.error.map_or(Ok(()), Err)
    }

    fn read(&mut self, into: &mut Block) -> io::Result<bool> {
        let mut bytes = [0; size_of::<Block>()];
        match self.file.read_exact(&mut bytes) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(error) => return Err(error),
        }
        let (sides, _) = bytes.as_chunks();
        for (side, bytes) in into.as_flattened_mut().iter_mut().zip(sides) {
            *side = f32::from_ne_bytes(*bytes);
        }
        Ok(true)
    }
}

fn write(file: &mut impl Write, block: &Block) -> io::Result<()> {
    let sides = block.as_flattened().iter();
    let bytes: Vec<u8> = sides.flat_map(|side| side.to_ne_bytes()).collect();
    file.write_all(&bytes)
}

impl MixBlocks for KeptMix {
    fn rewind(&mut self) {
        if let Err(error) = self.file.seek(SeekFrom::Start(0)) {
            self.error.get_or_insert(error);
        }
    }

    fn next(&mut self, into: &mut Block) -> bool {
        if self.error.is_some() {
            return false;
        }
        let read = self.read(into);
        read.unwrap_or_else(|error| {
            self.error = Some(error);
            false
        })
    }
}
