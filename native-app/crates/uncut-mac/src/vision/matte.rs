use std::fs;
use std::io;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::thread;

use objc2::rc::Retained;
use objc2_core_video::{CVPixelBuffer, kCVPixelFormatType_OneComponent8};
use objc2_vision::{
    VNGenerateForegroundInstanceMaskRequest, VNGeneratePersonSegmentationRequest,
    VNGeneratePersonSegmentationRequestQualityLevel, VNRequest, VNSequenceRequestHandler,
};
use uncut_analysis::vision::{MatteWriter, SeenFiles, Shot, Steady};
use uncut_core::vision::{Need, STEP_SECONDS};
use uncut_media::MediaError;
use uncut_media::tools::Tools;

use super::{Seen, each_frame, failed, sequence};
use crate::decode::copy_grey;

/// Frames looked at before the first one that counts, and after the last: what flickers is told
/// apart by the frames around it.
const BEFORE: f64 = 0.3;
const AFTER: f64 = 0.55;
/// The longer side of a matte. Vision's own are about this large.
const LONGEST_SIDE: u32 = 1920;
/// Mattes that wait to be packed.
const WAITING: usize = 4;
/// Levels by which the pictures of two shots differ at least.
const CUT: f64 = 22.0;

/// Makes the mattes of these steps, each file as soon as it is whole, and tells the second of the
/// footage it has come to.
pub fn make_mattes(
    tools: &Tools,
    files: &SeenFiles,
    path: &Path,
    needs: Need,
    steps: Range<u32>,
    tell: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let (from, to) = (seconds_of(steps.start), seconds_of(steps.end));
    let (masks, packing) = sync_channel(WAITING);
    thread::scope(|scope| {
        let writer = scope.spawn(|| pack_all(files, needs, steps, packing));
        let looked = look(
            tools,
            path,
            needs,
            ((from - BEFORE).max(0.0), to + AFTER),
            &masks,
            tell,
        );
        drop(masks);
        let broken = |_| Err(MediaError::Encoder("the mattes couldn't be kept".into()));
        let written = writer.join().unwrap_or_else(broken);
        written.and(looked)
    })
}

fn seconds_of(step: u32) -> f64 {
    f64::from(step) * STEP_SECONDS
}

struct Mask {
    seconds: f64,
    until: f64,
    size: (u32, u32),
    alpha: Vec<u8>,
    is_cut: bool,
}

fn look(
    tools: &Tools,
    path: &Path,
    needs: Need,
    seconds: (f64, f64),
    masks: &SyncSender<Mask>,
    tell: &mut dyn FnMut(f64),
) -> Result<(), MediaError> {
    let looker = Looker::new(needs);
    let mut sketch: Vec<u8> = Vec::new();
    each_frame(tools, path, seconds, &mut |seen| {
        let before = std::mem::replace(&mut sketch, seen.picture()?.sketch(&seen.frame)?);
        let (width, height) = seen.upright();
        let longest = f64::from(LONGEST_SIDE) / f64::from(width.max(height));
        let size = [width, height].map(|side| (f64::from(side) * longest.min(1.0)).round() as u32);
        let mask = looker.look_at(seen)?;
        let mask = mask.map(|mask| copy_grey(&mask)).transpose()?;
        let (size, alpha) = match mask {
            Some((own, alpha)) => {
                let size = (size[0].min(own.0), size[1].min(own.1));
                (size, resized(alpha, own, size))
            }
            None => (
                (size[0], size[1]),
                vec![0; size[0] as usize * size[1] as usize],
            ),
        };
        let mask = Mask {
            seconds: seen.seconds(),
            until: seen.until(),
            size,
            alpha,
            is_cut: is_cut(&before, &sketch),
        };
        tell(seen.seconds());
        Ok(masks.send(mask).is_ok())
    })
}

pub(super) enum Looker {
    People {
        request: Retained<VNGeneratePersonSegmentationRequest>,
        sequence: Retained<VNSequenceRequestHandler>,
    },
    Subjects(Retained<VNGenerateForegroundInstanceMaskRequest>),
}

impl Looker {
    pub fn new(needs: Need) -> Self {
        if needs == Need::Subject {
            // SAFETY: a plain object without arguments.
            return Self::Subjects(unsafe { VNGenerateForegroundInstanceMaskRequest::new() });
        }
        // SAFETY: a plain object, told values that its class names.
        let request = unsafe {
            let request = VNGeneratePersonSegmentationRequest::new();
            request.setQualityLevel(VNGeneratePersonSegmentationRequestQualityLevel::Accurate);
            request.setOutputPixelFormat(kCVPixelFormatType_OneComponent8);
            request
        };
        Self::People {
            request,
            sequence: sequence(),
        }
    }

    /// None when there is nothing to keep.
    pub fn look_at(
        &self,
        seen: &Seen,
    ) -> Result<Option<objc2_core_foundation::CFRetained<CVPixelBuffer>>, MediaError> {
        match self {
            Self::People { request, sequence } => {
                seen.ask_next(sequence, &[request as &VNRequest])?;
                // SAFETY: the request was performed.
                let answers = unsafe { request.results() };
                let first = answers.and_then(|answers| answers.firstObject());
                // SAFETY: as above.
                Ok(first.map(|answer| unsafe { answer.pixelBuffer() }.into()))
            }
            Self::Subjects(request) => {
                let handler = seen.ask(&[request as &VNRequest])?;
                // SAFETY: the request was performed.
                let answers = unsafe { request.results() };
                let Some(answer) = answers.and_then(|answers| answers.firstObject()) else {
                    return Ok(None);
                };
                // SAFETY: the instances are its own, and the handler is the one that found them.
                let mask = unsafe {
                    let instances = answer.allInstances();
                    if instances.count() == 0 {
                        return Ok(None);
                    }
                    answer.generateScaledMaskForImageForInstances_fromRequestHandler_error(
                        &instances, &handler,
                    )
                };
                let mask = mask.map_err(|error| failed(&error))?;
                Ok(Some(mask.into()))
            }
        }
    }
}

fn is_cut(before: &[u8], now: &[u8]) -> bool {
    if before.len() != now.len() || now.is_empty() {
        return false;
    }
    let pairs = before.iter().zip(now);
    let sum: u64 = pairs
        .map(|(one, other)| u64::from(one.abs_diff(*other)))
        .sum();
    sum as f64 / now.len() as f64 >= CUT
}

/// Each pixel is the mean of a box around its place, as wide as the picture shrinks.
fn resized(alpha: Vec<u8>, from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    if from == to {
        return alpha;
    }
    let across = shares(from.0, to.0);
    let down = shares(from.1, to.1);
    let width = from.0 as usize;
    let mut rows = vec![0_f32; to.0 as usize * from.1 as usize];
    for (row, own) in rows
        .chunks_exact_mut(to.0 as usize)
        .zip(alpha.chunks_exact(width))
    {
        for (pixel, (first, weights)) in row.iter_mut().zip(&across) {
            let taken = own[*first..].iter().zip(weights);
            *pixel = taken
                .map(|(level, weight)| f32::from(*level) * weight)
                .sum();
        }
    }
    let mut small = Vec::with_capacity(to.0 as usize * to.1 as usize);
    let mut sums = vec![0_f32; to.0 as usize];
    for (first, weights) in &down {
        sums.fill(0.0);
        let own = rows.chunks_exact(to.0 as usize).skip(*first);
        for (row, weight) in own.zip(weights) {
            for (sum, level) in sums.iter_mut().zip(row) {
                *sum += level * weight;
            }
        }
        small.extend(sums.iter().map(|sum| (sum + 0.5) as u8));
    }
    small
}

/// The first pixel that each smaller one is made of, and how much of it and the next ones it takes.
fn shares(from: u32, to: u32) -> Vec<(usize, Vec<f32>)> {
    let ratio = f64::from(from) / f64::from(to);
    let share = |at: u32| {
        let (start, end) = (f64::from(at) * ratio, f64::from(at + 1) * ratio);
        let first = start.floor() as u32;
        let last = (end.ceil() as u32).min(from);
        let weights = (first..last).map(|pixel| {
            let inside = end.min(f64::from(pixel + 1)) - start.max(f64::from(pixel));
            (inside / ratio) as f32
        });
        (first as usize, weights.collect())
    };
    (0..to).map(share).collect()
}

/// Steadies the mattes and puts them into the files of their steps.
fn pack_all(
    files: &SeenFiles,
    needs: Need,
    steps: Range<u32>,
    masks: Receiver<Mask>,
) -> Result<(), MediaError> {
    let mut steady = Steady::default();
    let mut packer = Packer {
        files,
        needs,
        next: steps.start,
        end: steps.end,
        open: Vec::new(),
        last: None,
    };
    let mut size = None;
    for mask in masks {
        let own = *size.get_or_insert(mask.size);
        let alpha = if mask.size == own {
            mask.alpha
        } else {
            resized_to(mask.alpha, mask.size, own)
        };
        let shot = Shot {
            seconds: mask.seconds,
            until: mask.until,
            alpha,
            is_cut: mask.is_cut,
        };
        for shot in steady.push(shot) {
            packer.add(own, &shot)?;
        }
    }
    let Some(size) = size else {
        return Err(MediaError::Decoder("it has no pictures there".into()));
    };
    for shot in steady.finish() {
        packer.add(size, &shot)?;
    }
    packer.finish(size)
}

/// For a video whose pictures change their size on the way.
fn resized_to(alpha: Vec<u8>, from: (u32, u32), to: (u32, u32)) -> Vec<u8> {
    if from.0 >= to.0 && from.1 >= to.1 {
        return resized(alpha, from, to);
    }
    let at = |place: u32, from: u32, to: u32| {
        (u64::from(place) * u64::from(from) / u64::from(to)) as usize
    };
    let rows = (0..to.1).flat_map(|row| {
        let own = at(row, from.1, to.1) * from.0 as usize;
        (0..to.0).map(move |column| own + at(column, from.0, to.0))
    });
    rows.map(|pixel| alpha[pixel]).collect()
}

struct Packer<'a> {
    files: &'a SeenFiles,
    needs: Need,
    /// The first step without a file, and the one that is no longer asked for.
    next: u32,
    end: u32,
    open: Vec<Open>,
    last: Option<Vec<u8>>,
}

struct Open {
    step: u32,
    temporary: PathBuf,
    writer: MatteWriter,
}

impl Packer<'_> {
    fn add(&mut self, size: (u32, u32), shot: &Shot) -> Result<(), MediaError> {
        while let Some(at) = self
            .open
            .iter()
            .position(|open| shot.seconds >= seconds_of(open.step + 1))
        {
            let done = self.open.remove(at);
            self.publish(done)?;
        }
        let is_wanted = shot.until > seconds_of(self.next.min(self.end)) || !self.open.is_empty();
        if !is_wanted {
            return Ok(());
        }
        while self.next < self.end && shot.until > seconds_of(self.next) {
            let step = self.next;
            self.begin(step, size)?;
        }
        if self.open.is_empty() {
            return Ok(());
        }
        let packed = MatteWriter::pack(&shot.alpha)?;
        for open in &mut self.open {
            open.writer.add(shot.seconds, &packed)?;
        }
        self.last = Some(packed);
        Ok(())
    }

    fn begin(&mut self, step: u32, size: (u32, u32)) -> io::Result<()> {
        let temporary = self.files.temporary(&self.files.mattes(self.needs, step))?;
        let writer = MatteWriter::new(&temporary, size)?;
        self.open.push(Open {
            step,
            temporary,
            writer,
        });
        self.next = step + 1;
        Ok(())
    }

    fn publish(&self, done: Open) -> io::Result<()> {
        done.writer.finish()?;
        fs::rename(&done.temporary, self.files.mattes(self.needs, done.step))
    }

    /// A video may end before its steps do: its last frame stays then.
    fn finish(mut self, size: (u32, u32)) -> Result<(), MediaError> {
        while self.next < self.end {
            let step = self.next;
            self.begin(step, size)?;
            if let (Some(open), Some(last)) = (self.open.last_mut(), &self.last) {
                open.writer.add(seconds_of(step), last)?;
            }
        }
        for open in std::mem::take(&mut self.open) {
            self.publish(open)?;
        }
        Ok(())
    }
}

impl Drop for Packer<'_> {
    fn drop(&mut self) {
        for open in &self.open {
            let _ = fs::remove_file(&open.temporary);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_mask_keeps_its_levels() {
        let mask: Vec<u8> = (0..64).map(|at| if at % 8 < 4 { 0 } else { 200 }).collect();
        assert_eq!(
            resized(mask.clone(), (8, 8), (4, 2)),
            [0, 0, 200, 200, 0, 0, 200, 200]
        );
        let thirds = resized(mask, (8, 8), (3, 1));
        assert_eq!((thirds[0], thirds[2]), (0, 200));
        assert!((95..=105).contains(&thirds[1]));
    }
}
