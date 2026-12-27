//! Where the letters of a text are in its box, for whoever types into it.

use std::ops::Range;

use uncut_core::clip_box::Rect;
use uncut_scene::{Laid, Line};

/// A place between two letters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stop {
    /// Of the text as it is written, with its marks.
    pub byte: usize,
    pub line: usize,
    pub x: f64,
    pub top: f64,
    pub height: f64,
}

/// The places of a text from its start to its end, in canvas pixels from the corner of its box.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letters {
    stops: Vec<Stop>,
}

impl Letters {
    /// `places` are the bytes of the written text at which the letters that show start, and its end.
    pub(crate) fn of(laid: &Laid, places: &[usize]) -> Self {
        let shown = laid.text.char_indices().map(|(at, _)| at);
        let shown: Vec<usize> = shown.chain([laid.text.len()]).collect();
        let last = places.last().copied().unwrap_or_default();
        let stops = shown.iter().enumerate().filter_map(|(index, at)| {
            let is_end = index + 1 == shown.len();
            let byte = if is_end { None } else { places.get(index) };
            stop_at(laid, *at, byte.copied().unwrap_or(last))
        });
        Self {
            stops: stops.collect(),
        }
    }

    pub fn at(&self, byte: usize) -> Stop {
        let stop = self.stops.get(self.index_of(byte));
        stop.copied().unwrap_or_default()
    }

    fn index_of(&self, byte: usize) -> usize {
        let index = self.stops.partition_point(|stop| stop.byte < byte);
        index.min(self.stops.len().saturating_sub(1))
    }

    pub fn nearest(&self, x: f64, y: f64) -> usize {
        let away = |stop: &Stop| {
            let below = (y - stop.top - stop.height).max(0.0);
            (below + (stop.top - y).max(0.0), (stop.x - x).abs())
        };
        let nearest = self.stops.iter().min_by(|one, other| {
            let (one, other) = (away(one), away(other));
            one.0.total_cmp(&other.0).then(one.1.total_cmp(&other.1))
        });
        nearest.map_or(0, |stop| stop.byte)
    }

    /// The byte so many lines further down, at the same distance from the left. Beyond the first and
    /// the last line that is the start and the end.
    pub fn lines_away(&self, byte: usize, lines: isize) -> usize {
        let from = self.at(byte);
        let Some(line) = from.line.checked_add_signed(lines) else {
            return 0;
        };
        let there = self.stops.iter().filter(|stop| stop.line == line);
        let nearest = there.min_by(|one, other| {
            let away = |stop: &Stop| (stop.x - from.x).abs();
            away(one).total_cmp(&away(other))
        });
        let last = self.stops.last();
        nearest.or(last).map_or(0, |stop| stop.byte)
    }

    /// An area per line that has some of the bytes.
    pub fn between(&self, bytes: Range<usize>) -> Vec<Rect> {
        let (first, last) = (self.index_of(bytes.start), self.index_of(bytes.end));
        let stops = self.stops.get(first..=last).unwrap_or_default();
        let lines = stops.chunk_by(|one, next| one.line == next.line);
        let areas = lines.map(|line| {
            let ends = line.iter().map(|stop| stop.x);
            let (left, right) = ends.fold((f64::MAX, f64::MIN), |(left, right), x| {
                (left.min(x), right.max(x))
            });
            Rect {
                x: left,
                y: line[0].top,
                w: right - left,
                h: line[0].height,
            }
        });
        areas.filter(|area| area.w > 0.0).collect()
    }
}

fn stop_at(laid: &Laid, at: usize, byte: usize) -> Option<Stop> {
    let index = line_of(laid, at)?;
    let line = &laid.lines[index];
    Some(Stop {
        byte,
        line: index,
        x: x_of(laid, index, line, at),
        top: line.top,
        height: line.height,
    })
}

fn line_of(laid: &Laid, at: usize) -> Option<usize> {
    let mut lines = laid.lines.iter();
    let own = lines.position(|line| line.text.contains(&at));
    own.or_else(|| laid.lines.len().checked_sub(1))
}

/// Between the starts of two clusters, as in a letter with an accent of its own, it is the later one.
fn x_of(laid: &Laid, index: usize, line: &Line, at: usize) -> f64 {
    let runs = laid.runs.iter().filter(|run| run.line == index);
    let glyphs = runs.flat_map(|run| &run.glyphs);
    let mut end = line.x;
    for glyph in glyphs {
        if glyph.byte as usize >= at {
            return f64::from(glyph.x);
        }
        end = end.max(f64::from(glyph.x + glyph.advance));
    }
    end
}
