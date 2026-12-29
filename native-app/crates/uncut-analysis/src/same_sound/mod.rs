//! Finds where two recordings heard the same thing, and how far apart their clocks run.

mod line;
mod search;
mod trace;

use uncut_core::same_sound::SameSound;
use uncut_media::{Cancel, MediaError};

use self::line::{Spot, line_through};
use self::search::{APART, Peak, Piece, Search};
pub use self::trace::SoundTrace;

/// Clocks of recorders differ less than this: 7 s in an hour.
const MOST_PACE: f64 = 2e-3;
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
/// A part with less moments than this doesn't show where exactly it belongs.
const LEAST_MEASURED: usize = 500;
/// Of what a part of an alike piece has.
const PART_HEIGHT: f32 = 0.4;
/// A part with less going on than this, compared with its piece, says nothing.
const QUIET: f32 = 0.3;

/// With which recording each one heard the same, and how its times go with those. One that shares
/// nothing with that one may still share something with another that does. None for one that heard
/// something else than all others.
pub fn heard_together(
    traces: &[&SoundTrace],
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(f64),
) -> Result<Vec<Option<(usize, SameSound)>>, MediaError> {
    let mut found = vec![None; traces.len()];
    for first in 0..traces.len() {
        if found[first].is_some() {
            continue;
        }
        found[first] = Some((first, SameSound::default()));
        let mut placed = vec![(first, SameSound::default())];
        let mut next = 0;
        while let Some(&(known, before)) = placed.get(next) {
            next += 1;
            for index in first + 1..traces.len() {
                if found[index].is_some() {
                    continue;
                }
                if let Some(same) = same_sound(traces[known], traces[index], cancel)? {
                    let same = same.then(before);
                    found[index] = Some((first, same));
                    placed.push((index, same));
                }
            }
        }
        if placed.len() == 1 {
            found[first] = None;
        }
        on_progress((first + 1) as f64 / traces.len() as f64);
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
            let parts = parts.into_iter().filter(|(_, top)| top.height >= least);
            let parts: Vec<_> = parts.collect();
            alike += parts.len();
            squares += top.height.powi(2);
            spots.extend(spots_of(search, piece, top, &parts));
        }
        let is_certain =
            squares.sqrt() >= LEAST_STRENGTH && alike as f64 >= heard as f64 * LEAST_SHARE;
        (is_certain && !clear.is_empty()).then(|| line_through(&spots))
    }

    /// Where near this place the piece is most alike.
    fn top_in(&self, search: &Search, piece: &Piece) -> Option<Peak> {
        let reach = self.reach(piece.middle(), SLACK) as i64;
        let height = |lag| Some(search.at(piece.from, piece.length, lag)? / piece.usual);
        top_near(self.lag as i64, reach, height)
    }
}

/// A part of a piece, from one moment to another.
type Part = (usize, usize);

fn top_near(lag: i64, reach: i64, height: impl Fn(i64) -> Option<f32>) -> Option<Peak> {
    let near = (lag - reach..=lag + reach).filter_map(|lag| {
        let height = height(lag)?;
        Some(Peak { lag, height })
    });
    near.max_by(|one, other| one.height.total_cmp(&other.height))
}

/// The parts of a piece in which something goes on, and where each is most alike: with another
/// clock not all of them at the same place.
fn parts_of(search: &Search, piece: &Piece, top: Peak) -> Vec<(Part, Peak)> {
    let Some((from, to)) = search.shared(piece.from, piece.length, top.lag) else {
        return Vec::new();
    };
    let whole = search.liveliness((from, to), top.lag);
    let cut = |part: usize| from + (to - from) * part / PARTS;
    let parts = (0..PARTS).map(|part| (cut(part), cut(part + 1)));
    let lively = parts.filter(|part| search.liveliness(*part, top.lag) >= whole * QUIET);
    let reach = (MOST_PACE * (to - from) as f64 / 2.0).ceil() as i64;
    let tops = lively.filter_map(|part| {
        let height = |lag| Some(search.at_part(part, lag)? / piece.usual);
        let top = top_near(top.lag, reach, height)?;
        Some((part, top))
    });
    tops.collect()
}

/// Where the parts of a piece belong. One that is too short for that is measured as a whole.
fn spots_of(search: &Search, piece: &Piece, top: Peak, parts: &[(Part, Peak)]) -> Vec<Spot> {
    let is_long = parts
        .iter()
        .all(|((from, to), _)| to - from >= LEAST_MEASURED);
    if is_long && !parts.is_empty() {
        let spots = parts.iter();
        let spots = spots.map(|(part, top)| Spot::between_moments(search, piece, *part, *top));
        return spots.collect();
    }
    let whole = (piece.from, piece.from + piece.length);
    let part = search
        .shared(piece.from, piece.length, top.lag)
        .unwrap_or(whole);
    vec![Spot::between_moments(search, piece, part, top)]
}

#[cfg(test)]
mod tests;
