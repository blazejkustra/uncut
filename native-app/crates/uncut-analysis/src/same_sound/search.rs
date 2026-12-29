//! Where pieces of one sound are heard in another, at every place they could be.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use uncut_media::{Cancel, MediaError};

use super::trace::{BANDS, Moment, SoundTrace};

/// The moments of a piece: 41 seconds.
const PIECE: usize = 4096;
/// Pieces of a long sound are spread over it.
const MOST_PIECES: usize = 64;
/// Two sounds that share less than this many moments can't be told from others.
const LEAST_SHARED: usize = 300;
const SIZE: usize = 2 * PIECE;
/// Kept of a piece.
const PEAKS: usize = 12;
/// Two peaks are this many moments apart, or they are one.
pub(super) const APART: i64 = 20;

/// A place where a piece may be heard: the moment of the long sound at which the short one would
/// begin, and how much more alike they are there than usual.
#[derive(Clone, Copy, Debug)]
pub(super) struct Peak {
    pub lag: i64,
    pub height: f32,
}

pub(super) struct Piece {
    pub from: usize,
    pub length: usize,
    pub peaks: Vec<Peak>,
    /// The usual likeness of the piece to a place where it isn't.
    pub usual: f32,
}

impl Piece {
    pub fn middle(&self) -> f64 {
        self.from as f64 + self.length as f64 / 2.0
    }
}

/// The sum of squares up to each moment.
struct Energy(Vec<u64>);

impl Energy {
    fn of(moments: &[Moment]) -> Self {
        let mut sum = 0;
        let sums = moments.iter().map(|moment| {
            sum += moment
                .iter()
                .map(|step| i64::from(*step).pow(2) as u64)
                .sum::<u64>();
            sum
        });
        Self(std::iter::once(0).chain(sums).collect())
    }

    fn between(&self, from: usize, to: usize) -> f32 {
        (self.0[to] - self.0[from]) as f32
    }
}

struct Looked {
    piece: Piece,
    spectra: Vec<Vec<Complex<f32>>>,
    squares: f64,
    places: u64,
}

pub(super) struct Search<'a> {
    long: &'a [Moment],
    short: &'a [Moment],
    long_energy: Energy,
    short_energy: Energy,
}

impl<'a> Search<'a> {
    pub fn new(long: &'a SoundTrace, short: &'a SoundTrace) -> Self {
        Self {
            long: &long.moments,
            short: &short.moments,
            long_energy: Energy::of(&long.moments),
            short_energy: Energy::of(&short.moments),
        }
    }

    /// The part of a piece that lies on the long sound when the short one begins at `lag`.
    pub fn shared(&self, from: usize, length: usize, lag: i64) -> Option<(usize, usize)> {
        let part = self.on_long((from, from + length), lag)?;
        (part.1 - part.0 >= LEAST_SHARED).then_some(part)
    }

    fn on_long(&self, (from, to): (usize, usize), lag: i64) -> Option<(usize, usize)> {
        let first = (-lag).max(from as i64);
        let last = (self.long.len() as i64 - lag).min(to as i64);
        (last > first).then_some((first as usize, last as usize))
    }

    /// How much goes on in both, for each moment.
    pub fn liveliness(&self, (first, last): (usize, usize), lag: i64) -> f32 {
        self.energy((first, last), lag) / (last - first).max(1) as f32
    }

    fn energy(&self, (first, last): (usize, usize), lag: i64) -> f32 {
        let on_long = |moment: usize| (moment as i64 + lag) as usize;
        let long = self.long_energy.between(on_long(first), on_long(last));
        (long * self.short_energy.between(first, last)).sqrt()
    }

    /// How alike they are when the short one begins at `lag`, for a part of the short one. Sounds
    /// with nothing in common are near 0, at any length, with a spread that is about the same.
    fn likeness(&self, dot: f32, lag: i64, part: (usize, usize)) -> Option<f32> {
        let both = self.energy(part, lag);
        (both > 0.0).then(|| dot / both * ((part.1 - part.0) as f32).sqrt())
    }

    /// The likeness at one place, moment by moment.
    pub fn at(&self, from: usize, length: usize, lag: i64) -> Option<f32> {
        self.likeness_of(self.shared(from, length, lag)?, lag)
    }

    /// The likeness of a part, however short, as far as it lies on the long sound.
    pub fn at_part(&self, part: (usize, usize), lag: i64) -> Option<f32> {
        self.likeness_of(self.on_long(part, lag)?, lag)
    }

    fn likeness_of(&self, (first, last): (usize, usize), lag: i64) -> Option<f32> {
        let long = &self.long[(first as i64 + lag) as usize..];
        let pairs = self.short[first..last].iter().zip(long);
        let dot: i64 = pairs
            .map(|(one, other)| {
                let steps = one.iter().zip(other);
                i64::from(
                    steps
                        .map(|(one, other)| i32::from(*one) * i32::from(*other))
                        .sum::<i32>(),
                )
            })
            .sum();
        self.likeness(dot as f32, lag, (first, last))
    }

    /// The pieces of the short sound with the places in the long one where each may be heard.
    pub fn pieces(&self, cancel: &Cancel) -> Result<Vec<Piece>, MediaError> {
        let mut planner = RealFftPlanner::<f32>::new();
        let there = planner.plan_fft_forward(SIZE);
        let back = planner.plan_fft_inverse(SIZE);
        let mut looked: Vec<_> = pieces_of(self.short.len())
            .into_iter()
            .map(|(from, length)| Looked {
                spectra: spectra_of(&self.short[from..from + length], &there),
                piece: Piece {
                    from,
                    length,
                    peaks: Vec::new(),
                    usual: 0.0,
                },
                squares: 0.0,
                places: 0,
            })
            .collect();
        // A block starts a piece earlier than the first moment, for sounds that begin before it.
        let blocks = (self.long.len() + PIECE).div_ceil(PIECE);
        for block in 0..blocks {
            if cancel.is_cancelled() {
                return Err(MediaError::Cancelled);
            }
            let start = block as i64 * PIECE as i64 - PIECE as i64;
            let spectra = spectra_of(&self.block(start), &there);
            for looked in &mut looked {
                self.look(looked, start, &spectra, &back);
            }
        }
        Ok(looked.into_iter().map(finished).collect())
    }

    fn block(&self, start: i64) -> Vec<Moment> {
        let moment = |at: i64| usize::try_from(at).ok().and_then(|at| self.long.get(at));
        let moments = (start..start + SIZE as i64).map(moment);
        moments
            .map(|moment| moment.copied().unwrap_or_default())
            .collect()
    }

    /// Notes where in this block the piece is alike.
    fn look(
        &self,
        looked: &mut Looked,
        start: i64,
        block: &[Vec<Complex<f32>>],
        back: &Arc<dyn ComplexToReal<f32>>,
    ) {
        let mut product = back.make_input_vec();
        for (block, piece) in block.iter().zip(&looked.spectra) {
            for ((sum, block), piece) in product.iter_mut().zip(block).zip(piece) {
                *sum += block * piece.conj();
            }
        }
        for end in [0, SIZE / 2] {
            product[end].im = 0.0;
        }
        let mut dots = back.make_output_vec();
        back.process(&mut product, &mut dots)
            .expect("the buffers have the lengths the transform asked for");
        let Piece { from, length, .. } = looked.piece;
        for (offset, dot) in dots[..PIECE].iter().enumerate() {
            let lag = start + offset as i64 - from as i64;
            let Some(part) = self.shared(from, length, lag) else {
                continue;
            };
            let Some(height) = self.likeness(dot / SIZE as f32, lag, part) else {
                continue;
            };
            looked.squares += f64::from(height).powi(2);
            looked.places += 1;
            note(&mut looked.piece.peaks, Peak { lag, height });
        }
    }
}

/// Keeps the highest peaks. The places come in order.
fn note(peaks: &mut Vec<Peak>, peak: Peak) {
    if let Some(near) = peaks.iter_mut().find(|it| peak.lag - it.lag < APART) {
        if near.height < peak.height {
            *near = peak;
        }
        return;
    }
    if peaks.len() < PEAKS {
        peaks.push(peak);
        return;
    }
    let lowest = peaks
        .iter_mut()
        .min_by(|one, other| one.height.total_cmp(&other.height));
    if let Some(lowest) = lowest.filter(|it| it.height < peak.height) {
        *lowest = peak;
    }
}

/// Heights become multiples of what is usual for the piece.
fn finished(looked: Looked) -> Piece {
    let usual = (looked.squares / looked.places.max(1) as f64).sqrt() as f32;
    let usual = usual.max(f32::MIN_POSITIVE);
    let mut piece = looked.piece;
    piece.usual = usual;
    for peak in &mut piece.peaks {
        peak.height /= usual;
    }
    piece
}

/// Where each piece begins, and its length.
fn pieces_of(length: usize) -> Vec<(usize, usize)> {
    if length <= PIECE {
        return vec![(0, length)];
    }
    let count = length.div_ceil(PIECE).min(MOST_PIECES);
    let last = (length - PIECE) as f64;
    let step = last / (count - 1) as f64;
    (0..count)
        .map(|piece| ((piece as f64 * step) as usize, PIECE))
        .collect()
}

fn spectra_of(
    moments: &[Moment],
    transform: &Arc<dyn RealToComplex<f32>>,
) -> Vec<Vec<Complex<f32>>> {
    let mut input = transform.make_input_vec();
    let band = |band: usize| {
        input.fill(0.0);
        for (into, moment) in input.iter_mut().zip(moments) {
            *into = f32::from(moment[band]);
        }
        let mut spectrum = transform.make_output_vec();
        transform
            .process(&mut input, &mut spectrum)
            .expect("the buffers have the lengths the transform asked for");
        spectrum
    };
    (0..BANDS).map(band).collect()
}
