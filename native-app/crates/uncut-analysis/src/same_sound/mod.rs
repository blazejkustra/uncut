//! Finds where two recordings heard the same thing, and how far apart their clocks run.

mod line;
mod search;
mod trace;

use uncut_core::same_sound::SameSound;
use uncut_media::{Cancel, MediaError};

use self::line::{Spot, line_through};
use self::search::{APART, Peak, Piece, Search};
pub use self::trace::SoundTrace;

/// Clocks of recorders differ less than this: 1.8 s in an hour.
const MOST_PACE: f64 = 5e-4;
/// How far a peak can be from where it belongs, in moments.
const SLACK: f64 = 5.0;
/// The best place is this much better than the next one. Measured: at most 1.4 for different
/// talks, for the same beat that comes back and for one jingle before two talks, at least 2 for
/// recordings of the same ten seconds.
const LEAST_LEAD: f32 = 1.6;
/// How much more alike than usual a piece has to be to show anything by itself.
const LEAST_HEIGHT: f32 = 5.0;
/// Of what such pieces have for their length. One with less speaks against the place.
const LEAST_OF_USUAL: f32 = 0.5;
/// The same for all pieces together. In 16000 pairs of recordings of different things, 5
/// seconds to 10 minutes long, no place reached this with the other conditions met.
const LEAST_STRENGTH: f32 = 8.0;
/// Of the parts of the time that both recorded, those in which they are alike.
const LEAST_SHARE: f64 = 0.6;
const PARTS: usize = 4;
/// Of what a part of an alike piece has.
const PART_HEIGHT: f32 = 0.4;
/// A part with less going on than this, compared with its piece, says nothing.
const QUIET: f32 = 0.3;

/// How the times of each recording go with those of the first. One that shares nothing with the
/// first may still share something with one that does.
pub fn heard_together(
    traces: &[&SoundTrace],
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(f64),
) -> Result<Vec<Option<SameSound>>, MediaError> {
    let mut found = vec![None; traces.len()];
    let mut placed = vec![0];
    if let Some(first) = found.first_mut() {
        *first = Some(SameSound::default());
    }
    let mut next = 0;
    while let Some(&known) = placed.get(next) {
        next += 1;
        for index in 0..traces.len() {
            if found[index].is_some() {
                continue;
            }
            let same = same_sound(traces[known], traces[index], cancel)?;
            if let Some((same, known)) = same.zip(found[known]) {
                found[index] = Some(same.then(known));
                placed.push(index);
            }
            on_progress(placed.len() as f64 / traces.len() as f64);
        }
    }
    Ok(found)
}

/// How the times of `other` go with those of `one`. None when it isn't certain that they heard the
/// same.
fn same_sound(
    one: &SoundTrace,
    other: &SoundTrace,
    cancel: &Cancel,
) -> Result<Option<SameSound>, MediaError> {
    let is_turned = one.moments.len() < other.moments.len();
    let (long, short) = if is_turned {
        (other, one)
    } else {
        (one, other)
    };
    let search = Search::new(long, short);
    let pieces = search.pieces(cancel)?;
    let found = Place::of(&pieces).and_then(|place| place.confirmed(&search, &pieces));
    Ok(found.map(|found| if is_turned { found.turned() } else { found }))
}

/// A place where the short sound may begin in the long one.
struct Place {
    lag: f64,
    /// The moment of the short sound at which that was measured.
    middle: f64,
}

impl Place {
    /// The one that most pieces speak for. None when another one is nearly as good.
    fn of(pieces: &[Piece]) -> Option<Self> {
        let (best, height) = Self::best(pieces, |_, _| true)?;
        let (_, next) = Self::best(pieces, |piece, peak| {
            best.misses(piece.middle(), peak.lag, APART as f64)
        })
        .unwrap_or((
            Self {
                lag: 0.0,
                middle: 0.0,
            },
            0.0,
        ));
        (height >= next * LEAST_LEAD).then_some(best)
    }

    fn best(pieces: &[Piece], counts: impl Fn(&Piece, &Peak) -> bool) -> Option<(Self, f32)> {
        let peaks = pieces.iter().map(|piece| {
            let peaks = piece.peaks.iter().filter(|peak| counts(piece, peak));
            (piece.middle(), peaks.copied().collect::<Vec<_>>())
        });
        let peaks: Vec<_> = peaks.collect();
        let places = peaks.iter().flat_map(|(middle, peaks)| {
            peaks.iter().map(|peak| Self {
                lag: peak.lag as f64,
                middle: *middle,
            })
        });
        let measured = places.map(|place| {
            let height = |(middle, peaks): &(f64, Vec<Peak>)| {
                let near = peaks
                    .iter()
                    .filter(|it| !place.misses(*middle, it.lag, SLACK));
                near.map(|it| it.height).fold(0.0, f32::max)
            };
            let height = peaks.iter().map(height).sum::<f32>();
            (place, height)
        });
        measured.max_by(|(_, one), (_, other)| one.total_cmp(other))
    }

    fn reach(&self, middle: f64, slack: f64) -> f64 {
        slack + MOST_PACE * (middle - self.middle).abs()
    }

    fn misses(&self, middle: f64, lag: i64, slack: f64) -> bool {
        (lag as f64 - self.lag).abs() > self.reach(middle, slack)
    }

    /// Listens again at this place alone, all the time that both recorded.
    fn confirmed(&self, search: &Search, pieces: &[Piece]) -> Option<SameSound> {
        let tops = pieces.iter().filter_map(|piece| {
            let top = self.top_in(search, piece)?;
            let (from, to) = search.shared(piece.from, piece.length, top.lag)?;
            let usual = ((to - from) as f32).sqrt();
            Some((piece, top, usual))
        });
        let tops: Vec<_> = tops.collect();
        let clear = tops.iter().filter(|(_, top, _)| top.height >= LEAST_HEIGHT);
        let clear: Vec<_> = clear.map(|(_, top, usual)| top.height / usual).collect();
        let usual_height = clear.iter().sum::<f32>() / clear.len().max(1) as f32;

        let (mut alike, mut heard, mut squares) = (0, 0, 0.0);
        let mut spots = Vec::new();
        for (piece, top, usual) in tops {
            let parts = parts_of(search, piece, top);
            heard += parts.len();
            if top.height < usual_height * usual * LEAST_OF_USUAL {
                continue;
            }
            let least = top.height / (PARTS as f32).sqrt() * PART_HEIGHT;
            alike += parts.iter().filter(|part| **part >= least).count();
            squares += top.height.powi(2);
            spots.push(Spot::between_moments(search, piece, top));
        }
        let is_certain =
            squares.sqrt() >= LEAST_STRENGTH && alike as f64 >= heard as f64 * LEAST_SHARE;
        (is_certain && !clear.is_empty()).then(|| line_through(&spots))
    }

    /// Where near this place the piece is most alike.
    fn top_in(&self, search: &Search, piece: &Piece) -> Option<Peak> {
        let reach = self.reach(piece.middle(), SLACK) as i64;
        let lag = self.lag as i64;
        let near = (lag - reach..=lag + reach).filter_map(|lag| {
            let height = search.at(piece.from, piece.length, lag)? / piece.usual;
            Some(Peak { lag, height })
        });
        near.max_by(|one, other| one.height.total_cmp(&other.height))
    }
}

/// How alike the parts of a piece are in which something goes on.
fn parts_of(search: &Search, piece: &Piece, top: Peak) -> Vec<f32> {
    let Some((from, to)) = search.shared(piece.from, piece.length, top.lag) else {
        return Vec::new();
    };
    let whole = search.liveliness((from, to), top.lag);
    let cut = |part: usize| from + (to - from) * part / PARTS;
    let parts = (0..PARTS).map(|part| (cut(part), cut(part + 1)));
    let lively = parts.filter(|part| search.liveliness(*part, top.lag) >= whole * QUIET);
    let heights = lively.filter_map(|part| search.likeness_of(part, top.lag));
    heights.map(|height| height / piece.usual).collect()
}

#[cfg(test)]
mod tests;
