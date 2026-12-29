use uncut_media::{MediaError, SoundInfo, SoundSource};

/// Seconds of the file read at a time. The first part is short, so that a sound soon plays.
const FIRST_PART: u64 = 1;
const LONGEST_PART: u64 = 8;

/// A sound that plays from its end to its beginning. A file is read forwards, so it is read part
/// by part.
pub struct Backwards {
    source: Box<dyn SoundSource>,
    length: u64,
    /// Interleaved, as it is in the file.
    part: Vec<f32>,
    /// Where in the file the part begins.
    part_from: u64,
    next_part: u64,
}

impl Backwards {
    /// `seconds`: how long the media lasts.
    pub fn new(source: Box<dyn SoundSource>, seconds: f64) -> Self {
        let rate = source.info().rate;
        Self {
            length: (seconds * f64::from(rate)).round() as u64,
            part: Vec::new(),
            part_from: 0,
            next_part: FIRST_PART * u64::from(rate),
            source,
        }
    }

    fn channels(&self) -> usize {
        usize::from(self.source.info().channels)
    }

    fn part_end(&self) -> u64 {
        self.part_from + (self.part.len() / self.channels()) as u64
    }

    /// Reads the part of the file that ends with a sample. What the file lacks is silent.
    fn read_part_up_to(&mut self, last: u64) -> Result<(), MediaError> {
        let end = last + 1;
        let is_going_on = end == self.part_from;
        let rate = u64::from(self.source.info().rate);
        let longest = LONGEST_PART * rate;
        let count = if is_going_on {
            self.next_part
        } else {
            FIRST_PART * rate
        };
        self.next_part = (2 * count).min(longest);
        self.part_from = end.saturating_sub(count);
        self.part.clear();
        let channels = self.channels();
        self.part
            .resize((end - self.part_from) as usize * channels, 0.0);
        let read = read_all(&mut *self.source, self.part_from, &mut self.part, channels);
        if read.is_err() {
            self.part.clear();
        }
        read
    }
}

fn read_all(
    source: &mut dyn SoundSource,
    from: u64,
    into: &mut [f32],
    channels: usize,
) -> Result<(), MediaError> {
    let mut done = 0;
    while done < into.len() {
        let count = source.read(from + (done / channels) as u64, &mut into[done..])?;
        if count == 0 {
            break;
        }
        done += count * channels;
    }
    Ok(())
}

impl SoundSource for Backwards {
    fn info(&self) -> SoundInfo {
        SoundInfo {
            samples: self.length,
            ..self.source.info()
        }
    }

    fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError> {
        let channels = self.channels();
        let left = self.length.saturating_sub(at);
        let count = left.min((into.len() / channels) as u64);
        for (sample, out) in (at..at + count).zip(into.chunks_exact_mut(channels)) {
            let place = self.length - 1 - sample;
            if !(self.part_from..self.part_end()).contains(&place) {
                self.read_part_up_to(place)?;
            }
            let place = (place - self.part_from) as usize * channels;
            out.copy_from_slice(&self.part[place..][..channels]);
        }
        Ok(count as usize)
    }
}
