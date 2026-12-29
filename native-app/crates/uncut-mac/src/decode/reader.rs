use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use uncut_media::index::VideoIndex;
use uncut_media::trouble;
use uncut_media::{
    Alpha, Frame, FrameReader, MediaError, MediaFile, MediaTime, PixelLayout, Pixels, Read,
    SourceInfo,
};

use super::picture::NativePicture;
use super::session::{Format, Output, Sample, Session, Ticket, layout_of};
use super::{info_of, unsupported};

/// Frames the decoder may work on beyond those it has to hold back for their order.
const SPARE_FRAMES: usize = 3;
/// After so many frames without a picture the damage isn't a gap to play over.
const MOST_LOST: usize = 300;
const STOP_CHECK: Duration = Duration::from_millis(20);
const SILENCE: Duration = Duration::from_secs(5);

/// Frames of an indexed file, in the order they are shown, from a decoder that works ahead.
pub(super) struct VideoReader {
    file: Arc<MediaFile>,
    info: SourceInfo,
    format: Format,
    layout: PixelLayout,
    session: Option<Session>,
    size: Option<(u32, u32)>,
    is_size_new: bool,
    sender: Sender<Output>,
    outputs: Receiver<Output>,
    run: Run,
}

/// One decode from a sync sample on.
#[derive(Default)]
struct Run {
    number: u32,
    /// The next sample to hand over, in the order they are stored.
    next_sample: usize,
    /// The next frame to give out, in the order they are shown.
    next_rank: usize,
    /// Frames shown before this one lean on a sync sample the run didn't start with.
    first_rank: usize,
    /// Samples on the way to the first frame wanted that nothing after them needs.
    needless: HashSet<usize>,
    /// What was asked of the decoder: nothing while it works, then the picture or none.
    asked: BTreeMap<usize, Option<Result<NativePicture, i32>>>,
    /// How many frames in a row had no picture.
    lost: usize,
    /// Why no more samples can be read.
    broken: Option<MediaError>,
}

impl VideoReader {
    pub fn new(file: &Arc<MediaFile>) -> Result<Self, MediaError> {
        let index = file.index().ok_or_else(|| unsupported("it has no index"))?;
        let (sender, outputs) = channel();
        Ok(Self {
            info: info_of(file)?.clone(),
            format: Format::new(&index.entry)?,
            layout: layout_of(&index.entry),
            file: Arc::clone(file),
            session: None,
            size: None,
            is_size_new: false,
            sender,
            outputs,
            run: Run::default(),
        })
    }

    fn index(&self) -> Result<&VideoIndex, MediaError> {
        self.file
            .index()
            .ok_or_else(|| unsupported("it has no index"))
    }

    /// What can be left out from this sample to the first one that is shown from `target` on.
    fn needless(&self, from: usize, target: usize) -> Result<HashSet<usize>, MediaError> {
        let index = self.index()?;
        let shown = (from..index.len()).find(|sample| index.rank_of(*sample) >= target);
        let needless = shown.map(|shown| index.needless(self.file.bytes(), from..shown));
        Ok(needless.into_iter().flatten().collect())
    }

    /// Hands over the next sample. A damaged one is noted and left out.
    fn submit(&mut self) -> Result<(), MediaError> {
        let number = self.run.next_sample;
        let rank = self.index()?.rank_of(number);
        self.run.next_sample += 1;
        if rank < self.run.first_rank || self.run.needless.contains(&number) {
            return Ok(());
        }
        if self.session.is_none() {
            self.open_session()?;
        } else if self.is_size_new
            && let Some(sync) = self.index()?.handover(number)
        {
            self.open_session()?;
            if sync < number {
                self.hand_over(sync, false)?;
            }
        }
        self.hand_over(number, rank >= self.run.next_rank)
    }

    fn hand_over(&mut self, number: usize, is_shown: bool) -> Result<(), MediaError> {
        let index = self.index()?;
        let rank = index.rank_of(number);
        let place = index.samples()[number];
        let sample = Sample::read(
            self.file.bytes(),
            place.offset,
            place.size as usize,
            index.start(rank),
            &self.format,
        )?;
        let ticket = Ticket {
            run: self.run.number,
            rank: if is_shown {
                rank as u32
            } else {
                Ticket::UNSEEN
            },
        };
        let Some(session) = &self.session else {
            return Ok(());
        };
        let refused = session.decode(&sample, ticket, is_shown).err();
        if let Some(status) = refused {
            let result = Err(status);
            self.lose_if_gone(&Output { ticket, result })?;
        }
        if is_shown {
            self.run.asked.insert(rank, refused.map(Err));
        }
        Ok(())
    }

    fn open_session(&mut self) -> Result<(), MediaError> {
        self.session = None;
        let sender = Some(self.sender.clone());
        self.session = Some(Session::with_size(&self.format, self.size, sender)?);
        self.is_size_new = false;
        Ok(())
    }

    fn lose_if_gone(&mut self, output: &Output) -> Result<(), MediaError> {
        if output.is_session_lost() {
            self.session = None;
            return Err(MediaError::Decoder("VideoToolbox lost the decoder".into()));
        }
        Ok(())
    }

    fn receive(&mut self, output: Output) -> Result<(), MediaError> {
        if output.ticket.run != self.run.number {
            return Ok(());
        }
        self.lose_if_gone(&output)?;
        let rank = output.ticket.rank as usize;
        if let Some(asked) = self.run.asked.get_mut(&rank) {
            *asked = Some(output.result);
        }
        Ok(())
    }

    fn receive_all(&mut self) -> Result<(), MediaError> {
        while let Ok(output) = self.outputs.try_recv() {
            self.receive(output)?;
        }
        Ok(())
    }

    /// The most frames asked for at once, so that a decoder far ahead doesn't fill the memory.
    fn most_asked(&self) -> Result<usize, MediaError> {
        Ok(self.index()?.reorder_depth() + SPARE_FRAMES)
    }

    fn frame(&self, rank: usize, picture: NativePicture) -> Result<Frame, MediaError> {
        let index = self.index()?;
        let size = picture.size();
        Ok(Frame {
            start: index.start(rank),
            end: index.end(rank),
            size,
            source_size: if self.size.is_none() {
                size
            } else {
                self.info.size
            },
            rotation: self.info.rotation,
            layout: self.layout,
            colour: self.info.colour,
            mastering_peak: self.info.mastering_peak,
            alpha: if self.layout == PixelLayout::Rgba16Float {
                Alpha::Straight
            } else {
                Alpha::Opaque
            },
            pixels: Pixels::Native(Arc::new(picture)),
        })
    }
}

impl FrameReader for VideoReader {
    fn start_at(&mut self, at: MediaTime) -> Result<(), MediaError> {
        let index = self.index()?;
        let target = index.frame_at(at);
        let start = index.decode_start(target);
        let first_rank = index.rank_of(start);
        let is_ahead = self.session.is_some()
            && !self.is_size_new
            && self.run.broken.is_none()
            && target >= self.run.next_rank
            && start <= self.run.next_sample;
        if is_ahead {
            let needless = self.needless(self.run.next_sample, target)?;
            self.run.needless = needless;
            self.run.next_rank = target;
            self.run.asked = self.run.asked.split_off(&target);
            return Ok(());
        }
        if self.is_size_new || !index.forgets_the_past(self.file.bytes(), start) {
            self.session = None;
        }
        let needless = self.needless(start, target)?;
        self.run = Run {
            number: self.run.number.wrapping_add(1),
            next_sample: start,
            next_rank: target,
            first_rank,
            needless,
            ..Run::default()
        };
        Ok(())
    }

    fn next(&mut self, stop: &dyn Fn() -> bool) -> Result<Read, MediaError> {
        let mut heard = Instant::now();
        let most_asked = self.most_asked()?;
        loop {
            self.receive_all()?;
            let (rank, count) = (self.run.next_rank, self.index()?.len());
            if rank >= count {
                return Ok(Read::End);
            }
            if let Some(Some(result)) = self.run.asked.get_mut(&rank).map(Option::take) {
                self.run.asked.remove(&rank);
                self.run.next_rank += 1;
                match result {
                    Ok(picture) => {
                        self.run.lost = 0;
                        return Ok(Read::Frame(self.frame(rank, picture)?));
                    }
                    Err(_) if self.run.lost < MOST_LOST => self.run.lost += 1,
                    Err(status) => {
                        let text = trouble::told("its pictures can't be read here", status);
                        return Err(MediaError::Decoder(text));
                    }
                }
                continue;
            }
            if stop() {
                return Ok(Read::Stopped);
            }
            let is_asked = self.run.next_sample > self.index()?.sample_of(rank);
            let has_more = self.run.next_sample < count && self.run.broken.is_none();
            if has_more && (!is_asked || self.run.asked.len() < most_asked) {
                match self.submit() {
                    Err(error @ MediaError::Unreadable(_)) => self.run.broken = Some(error),
                    submitted => submitted?,
                }
                heard = Instant::now();
                continue;
            }
            if !self.run.asked.contains_key(&rank) {
                if let Some(error) = &self.run.broken {
                    return Err(error.clone());
                }
                self.run.next_rank += 1;
                continue;
            }
            match self.outputs.recv_timeout(STOP_CHECK) {
                Ok(output) => {
                    self.receive(output)?;
                    heard = Instant::now();
                }
                Err(RecvTimeoutError::Timeout) if heard.elapsed() > SILENCE => {
                    self.session = None;
                    return Err(MediaError::Stalled("VideoToolbox"));
                }
                Err(_) => {}
            }
        }
    }

    fn set_size(&mut self, size: Option<(u32, u32)>) {
        self.is_size_new |= size != self.size;
        self.size = size;
    }
}
