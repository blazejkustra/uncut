use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use super::{SoundInfo, SoundSource};
use crate::{MediaError, MediaFile};

/// In seconds, 11 MB of stereo at 48 kHz.
const LONGEST: u64 = 30;
const MOST_BYTES: usize = 32 << 20;
const PIECE: usize = 16 * 1024;

/// Keeps the decoded sound of short files that several clips play. Each clip would start an ffmpeg
/// otherwise, and starting it takes more than decoding the whole file.
#[derive(Default)]
pub struct SoundShelf {
    /// The last one asked for at the end.
    known: Mutex<VecDeque<Known>>,
}

struct Known {
    file: Weak<MediaFile>,
    sound: Arc<Whole>,
}

struct Whole {
    info: SoundInfo,
    /// Interleaved.
    samples: OnceLock<Result<Vec<f32>, MediaError>>,
}

struct Shelved {
    file: Arc<MediaFile>,
    sound: Arc<Whole>,
}

impl SoundShelf {
    /// Like `MediaFile::sound`. The first one who asks gets a decoder, which begins sooner.
    pub fn sound(&self, file: &Arc<MediaFile>) -> Result<Option<Box<dyn SoundSource>>, MediaError> {
        let Some(decoder) = file.sound()? else {
            return Ok(None);
        };
        let info = decoder.info();
        if info.samples > LONGEST * u64::from(info.rate) {
            return Ok(Some(decoder));
        }
        let Some(sound) = self.find_or_note(file, info) else {
            return Ok(Some(decoder));
        };
        let file = Arc::clone(file);
        Ok(Some(Box::new(Shelved { file, sound })))
    }

    /// None for a file nobody asked for before.
    fn find_or_note(&self, file: &Arc<MediaFile>, info: SoundInfo) -> Option<Arc<Whole>> {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.retain(|it| it.file.strong_count() > 0);
        let is_asked = |it: &Known| std::ptr::eq(it.file.as_ptr(), Arc::as_ptr(file));
        let found = known
            .iter()
            .position(is_asked)
            .and_then(|at| known.remove(at));
        let is_new = found.is_none();
        let asked = found.unwrap_or_else(|| Known {
            file: Arc::downgrade(file),
            sound: Arc::new(Whole {
                info,
                samples: OnceLock::new(),
            }),
        });
        let sound = Arc::clone(&asked.sound);
        known.push_back(asked);
        let mut bytes: usize = known.iter().map(|it| it.sound.bytes()).sum();
        while bytes > MOST_BYTES
            && let Some(oldest) = known.pop_front()
        {
            bytes -= oldest.sound.bytes();
        }
        (!is_new).then_some(sound)
    }
}

impl Whole {
    fn bytes(&self) -> usize {
        let samples = self.samples.get().and_then(|it| it.as_ref().ok());
        samples.map_or(0, |it| it.len() * size_of::<f32>())
    }
}

impl SoundSource for Shelved {
    fn info(&self) -> SoundInfo {
        self.sound.info
    }

    fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError> {
        let samples = self.sound.samples.get_or_init(|| decode(&self.file));
        let samples = samples.as_ref().map_err(Clone::clone)?;
        let channels = usize::from(self.sound.info.channels);
        let from = usize::try_from(at)
            .unwrap_or(usize::MAX)
            .saturating_mul(channels);
        let rest = samples.get(from..).unwrap_or_default();
        let count = rest.len().min(into.len() / channels * channels);
        into[..count].copy_from_slice(&rest[..count]);
        Ok(count / channels)
    }
}

fn decode(file: &Arc<MediaFile>) -> Result<Vec<f32>, MediaError> {
    let Some(mut decoder) = file.sound()? else {
        return Ok(Vec::new());
    };
    let info = decoder.info();
    let channels = usize::from(info.channels);
    let mut samples = Vec::with_capacity((info.samples as usize + PIECE) * channels);
    let mut piece = vec![0.0; PIECE * channels];
    loop {
        let count = decoder.read((samples.len() / channels) as u64, &mut piece)?;
        samples.extend_from_slice(&piece[..count * channels]);
        if count < PIECE {
            samples.shrink_to_fit();
            return Ok(samples);
        }
    }
}
