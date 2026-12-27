//! The mattes of a few seconds in one file: each frame packed on its own, so that any of them is
//! read in a moment.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::Arc;

use uncut_core::vision::frame_at;
use uncut_media::Matte;

const MAGIC: &[u8; 8] = b"UNCUTMT1";
const LEVEL: i32 = 1;
const ENTRY: usize = 20;
/// Magic, width and height at the start. The index is at the end, behind it where it starts.
const HEAD: u64 = 16;
const LONGEST_SIDE: u32 = 8192;
const MOST_FRAMES: usize = 1 << 16;

pub struct MatteWriter {
    file: BufWriter<File>,
    size: (u32, u32),
    at: u64,
    index: Vec<u8>,
}

impl MatteWriter {
    pub fn new(path: &Path, size: (u32, u32)) -> io::Result<Self> {
        let mut file = BufWriter::new(File::create(path)?);
        file.write_all(MAGIC)?;
        file.write_all(&size.0.to_le_bytes())?;
        file.write_all(&size.1.to_le_bytes())?;
        Ok(Self {
            file,
            size,
            at: HEAD,
            index: Vec::new(),
        })
    }

    /// `seconds` is where the frame starts.
    pub fn add(&mut self, seconds: f64, packed: &[u8]) -> io::Result<()> {
        self.file.write_all(packed)?;
        self.index.extend(seconds.to_le_bytes());
        self.index.extend(self.at.to_le_bytes());
        self.index.extend((packed.len() as u32).to_le_bytes());
        self.at += packed.len() as u64;
        Ok(())
    }

    pub fn pack(alpha: &[u8]) -> io::Result<Vec<u8>> {
        zstd::bulk::compress(alpha, LEVEL)
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn finish(mut self) -> io::Result<()> {
        self.file.write_all(&self.index)?;
        self.file.write_all(&self.at.to_le_bytes())?;
        self.file.into_inner()?.sync_all()
    }
}

pub struct MatteFile {
    file: File,
    size: (u32, u32),
    times: Vec<f64>,
    places: Vec<(u64, usize)>,
}

impl MatteFile {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let length = file.metadata()?.len();
        let broken = || io::Error::new(io::ErrorKind::InvalidData, "not a file of mattes");
        let mut head = [0; HEAD as usize];
        file.read_exact_at(&mut head, 0)?;
        let number =
            |at: usize| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let size = (number(8), number(12));
        let is_sized = [size.0, size.1]
            .iter()
            .all(|side| (1..=LONGEST_SIDE).contains(side));
        if &head[..8] != MAGIC || !is_sized || length < HEAD + 8 {
            return Err(broken());
        }
        let mut start = [0; 8];
        file.read_exact_at(&mut start, length - 8)?;
        let start = u64::from_le_bytes(start);
        let bytes = (length - 8).checked_sub(start).ok_or_else(broken)? as usize;
        if start < HEAD || !bytes.is_multiple_of(ENTRY) || bytes / ENTRY > MOST_FRAMES {
            return Err(broken());
        }
        let mut index = vec![0; bytes];
        file.read_exact_at(&mut index, start)?;
        let (mut times, mut places) = (Vec::new(), Vec::new());
        for entry in index.as_chunks::<ENTRY>().0 {
            let eight = |at: usize| -> [u8; 8] { std::array::from_fn(|byte| entry[at + byte]) };
            let packed = u32::from_le_bytes([entry[16], entry[17], entry[18], entry[19]]);
            let from = u64::from_le_bytes(eight(8));
            if from
                .checked_add(packed.into())
                .is_none_or(|end| end > start)
            {
                return Err(broken());
            }
            times.push(f64::from_le_bytes(eight(0)));
            places.push((from, packed as usize));
        }
        Ok(Self {
            file,
            size,
            times,
            places,
        })
    }

    /// The frame that shows at a second of the footage.
    pub fn frame_at(&self, seconds: f64) -> Option<usize> {
        (!self.times.is_empty()).then(|| frame_at(&self.times, seconds))
    }

    pub fn read(&self, frame: usize) -> io::Result<Matte> {
        let (from, length) = self.places[frame];
        let mut packed = vec![0; length];
        self.file.read_exact_at(&mut packed, from)?;
        let pixels = self.size.0 as usize * self.size.1 as usize;
        let alpha = zstd::bulk::decompress(&packed, pixels)?;
        if alpha.len() != pixels {
            let problem = "a matte isn't whole";
            return Err(io::Error::new(io::ErrorKind::InvalidData, problem));
        }
        Ok(Matte {
            size: self.size,
            alpha: Arc::from(alpha),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_matte_comes_back_at_the_time_of_its_frame() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.matte");
        let mut writer = MatteWriter::new(&path, (4, 2)).unwrap();
        for frame in 0..3 {
            let packed = MatteWriter::pack(&[frame * 100; 8]).unwrap();
            writer.add(f64::from(frame) / 30.0, &packed).unwrap();
        }
        writer.finish().unwrap();
        let file = MatteFile::open(&path).unwrap();
        let level = |seconds| {
            let matte = file.read(file.frame_at(seconds).unwrap()).unwrap();
            (matte.size, matte.alpha[7])
        };
        assert_eq!(
            [0.0, 0.05, 9.0].map(level),
            [((4, 2), 0), ((4, 2), 100), ((4, 2), 200)]
        );

        let whole = std::fs::read(&path).unwrap();
        std::fs::write(&path, &whole[..whole.len() - 9]).unwrap();
        assert!(MatteFile::open(&path).is_err());
    }
}
