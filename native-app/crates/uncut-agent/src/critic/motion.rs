//! What single frames can't show: a scan of small pictures for frames that flash up, holds, a late
//! start, stretches that say nothing, fast moves, and jumps where nothing should jump.

use std::ops::Range;

use uncut_compat::number::{round, to_fixed};

use super::Measured;
use super::cast::Cast;
use super::intent::Intent;
use super::picture::{Look, difference, is_between_footage};
use crate::hosts::Sample;

/// The least mean difference of something that jumps, from 0 to 1.
pub const LEAST_JUMP: f64 = 0.03;
/// A frame that flashes up differs so much more from its neighbours than they do from each other. A
/// cut stands out as much from the calmer side, and by less from the busier one.
const TIMES: f64 = 3.0;
const TIMES_BUSY: f64 = 1.5;
const LONGEST_FLASH: f64 = 0.05;
/// Below it nothing moves.
const STILL: f64 = 0.0015;
const HOLD: f64 = 1.0;
const LONGEST_STILL: f64 = 4.0;

/// Something moves from the start when so much changes within the window, or something is typed.
const OPENING: f64 = 1.0;
const OPENING_CHANGE: f64 = 0.015;
const OPENING_WINDOW: f64 = 0.15;
const OPENING_TYPED: f64 = 0.6;

const WEAK_FACT: f64 = 0.2;
const EMPTY_BLOCKER: f64 = 1.0 / 3.0;
const THIN_BLOCKER: f64 = 0.5;
/// For films that may rest.
const THIN_FINDING: f64 = 1.0;
/// Seconds at both ends of a film where it may fade.
const FADES: f64 = 1.0;

/// So much changes with every frame of a fast move, for so many frames.
pub const FAST: f64 = 0.06;
const FAST_FRAMES: usize = 3;
/// What the drop of the music brings is compared with as many frames before it.
const DROP_FRAMES: i64 = 4;
const MOST_LINES: usize = 14;

/// The film that the samples are from.
pub struct Film<'a> {
    pub part: &'a Range<i64>,
    pub fps: f64,
    /// Of a sample.
    pub width: usize,
    pub intent: Intent,
    pub cast: &'a Cast,
    /// The frame where the music drops.
    pub drop: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// For the critic.
    pub lines: Vec<String>,
    pub found: Vec<Measured>,
    /// The first and the last frame of every fast move.
    pub fast: Vec<(i64, i64)>,
}

/// `samples` in the order of their frames.
pub fn scan(samples: &[Sample], film: &Film) -> Facts {
    let mut scan = Scan {
        samples,
        film,
        steps: samples
            .windows(2)
            .map(|two| difference(&two[0], &two[1]))
            .collect(),
        facts: Facts::default(),
    };
    if samples.len() > 1 {
        let shown = samples.len();
        let count = film.part.end - film.part.start;
        scan.facts
            .lines
            .push(format!("Uncut compared {shown} of {count} frames."));
        scan.flashes();
        let starts_at = scan.opening();
        scan.holds(starts_at);
        scan.weak_stretches();
        scan.jumps();
        scan.fast_moves();
        scan.seam();
        scan.landing();
    }
    scan.facts.lines.truncate(MOST_LINES);
    scan.facts
}

struct Scan<'a> {
    samples: &'a [Sample],
    film: &'a Film<'a>,
    /// From each sample to the next.
    steps: Vec<f64>,
    facts: Facts,
}

impl Scan<'_> {
    fn seconds(&self, frame: i64) -> f64 {
        round(frame as f64 / self.film.fps * 100.0) / 100.0
    }

    fn moment(&self, frame: i64) -> String {
        format!("f {frame} ({} s)", to_fixed(self.seconds(frame), 2))
    }

    fn span(&self, from: i64, to: i64) -> String {
        let clock = |frame| to_fixed(self.seconds(frame), 2);
        format!("f {from} to f {to} ({} to {} s)", clock(from), clock(to))
    }

    fn tell(&mut self, line: String) {
        self.facts.lines.push(line);
    }

    fn find(&mut self, rule: &str, what: String, (from, to): (i64, i64), is_hard: bool) {
        let kind = match (rule, is_hard) {
            (_, true) => "blank",
            ("open", _) => "hook",
            _ => "motion",
        };
        self.facts.found.push(Measured {
            kind: kind.to_string(),
            rule: format!("motion:{rule}"),
            what,
            at: Some(self.seconds(from)),
            to: Some(self.seconds(to)),
            is_hard,
            is_finding: true,
        });
    }

    /// Whether the samples of these places are frames that follow each other.
    fn is_joined(&self, places: Range<usize>) -> bool {
        let run = self.samples.get(places).unwrap_or_default();
        !run.is_empty() && run.windows(2).all(|two| two[1].frame == two[0].frame + 1)
    }

    /// Frames unlike those on both sides, which are like each other.
    fn flashes(&mut self) {
        let longest = ((LONGEST_FLASH * self.film.fps) as usize).max(1);
        let mut at = 1;
        while at + 1 < self.samples.len() {
            let found = (1..=longest).find(|length| self.is_flash(at, *length));
            if let Some(length) = found {
                let (from, to) = (self.samples[at].frame, self.samples[at + length - 1].frame);
                let where_from = self.moment(from);
                let what = match length {
                    1 => format!(
                        "One frame flashes up that is unlike the frames around it: {where_from}."
                    ),
                    _ => format!(
                        "{length} frames flash up that are unlike the frames around them, from {where_from}."
                    ),
                };
                self.find("pop", what, (from, to), false);
                at += length;
            }
            at += 1;
        }
    }

    fn is_flash(&self, at: usize, length: usize) -> bool {
        if at + length >= self.samples.len() || !self.is_joined(at - 1..at + length + 1) {
            return false;
        }
        let back = difference(&self.samples[at - 1], &self.samples[at + length]);
        let least = LEAST_JUMP.max(TIMES * back);
        self.steps[at - 1] >= least && self.steps[at + length - 1] >= least
    }

    /// A film that starts late says so, and gives the frame where it does.
    fn opening(&mut self) -> Option<i64> {
        let Intent {
            is_one_take,
            needs_hook,
            ..
        } = self.film.intent;
        let start = self.film.part.start;
        let frames = |seconds: f64| start + round(seconds * self.film.fps) as i64;
        let starts_at = if is_one_take {
            self.first_change(frames(OPENING_WINDOW) - start)
                .filter(|_| !self.is_typed_by(frames(OPENING_TYPED)))
                .filter(|_| !self.drifts_until(frames(OPENING)))
        } else if needs_hook {
            let is_still = |sample: &&Sample| difference(&self.samples[0], sample) < STILL;
            let first = self.samples.iter().find(|sample| !is_still(sample));
            first.map(|sample| sample.frame)
        } else {
            None
        };
        let starts_at = starts_at.filter(|frame| *frame > frames(OPENING))?;
        let what = format!(
            "The film starts late: hardly anything moves before {}. The first second is what makes a viewer stay.",
            self.moment(starts_at)
        );
        self.find("open", what, (start, starts_at), false);
        Some(starts_at)
    }

    /// The first frame with something that changed within so many frames.
    fn first_change(&self, window: i64) -> Option<i64> {
        let (mut before, samples) = (0, self.samples);
        for (at, sample) in samples.iter().enumerate() {
            while before + 1 < at && sample.frame - samples[before + 1].frame >= window {
                before += 1;
            }
            if difference(&samples[before], sample) >= OPENING_CHANGE {
                return Some(sample.frame);
            }
        }
        samples.last().map(|sample| sample.frame + 1)
    }

    /// Whether something moved slowly all the time until that frame, as a camera does.
    fn drifts_until(&self, frame: i64) -> bool {
        let last = self.samples.partition_point(|sample| sample.frame <= frame) - 1;
        difference(&self.samples[0], &self.samples[last]) >= LEAST_JUMP
    }

    fn is_typed_by(&self, frame: i64) -> bool {
        let early = self.samples.partition_point(|sample| sample.frame <= frame);
        let Some(after) = self.samples.get(early) else {
            return false;
        };
        self.samples[..early]
            .windows(2)
            .any(|two| two[1].is_typed_since(&two[0], after, self.film.width))
    }

    fn holds(&mut self, starts_at: Option<i64>) {
        let mut start = 0;
        for at in 1..=self.samples.len() {
            let begun = &self.samples[start];
            let goes_on = self.samples.get(at).is_some_and(|sample| {
                difference(begun, sample) < STILL && !sample.has_new_ink(begun, self.film.width)
            });
            if goes_on {
                continue;
            }
            let (from, to) = (begun.frame, self.samples[at - 1].frame);
            start = at;
            let seconds = (to - from) as f64 / self.film.fps;
            if seconds <= HOLD {
                continue;
            }
            let what = format!(
                "Nothing moves for {} s: {}.",
                to_fixed(seconds, 1),
                self.span(from, to)
            );
            let is_told = starts_at.is_some_and(|frame| to < frame);
            let is_long = self.film.intent.is_one_take || seconds > LONGEST_STILL;
            if is_long && !is_told {
                self.find("hold", what.clone(), (from, to), false);
            }
            self.tell(what);
        }
    }

    /// Stretches that are empty, and those that say next to nothing.
    fn weak_stretches(&mut self) {
        let width = self.film.width;
        let is_empty = |sample: &Sample| sample.is_empty(width);
        let empty = self.runs(is_empty);
        for run in &empty {
            let run = *run;
            let what = format!(
                "The picture is empty, or as good as empty, for {} s: {}.",
                self.length(run),
                self.span(run.0, run.1)
            );
            self.weak("empty", what, run, (WEAK_FACT, EMPTY_BLOCKER));
        }
        let limits = match self.film.intent.is_one_take {
            true => (WEAK_FACT, THIN_BLOCKER),
            false => (THIN_FINDING, f64::INFINITY),
        };
        let is_told = |run: &(i64, i64)| empty.iter().any(|it| it.0 <= run.1 && run.0 <= it.1);
        let mut thin = self.runs(|sample| is_empty(sample) || sample.is_thin(width));
        thin.retain(|run| !is_told(run));
        for run in thin {
            let what = format!(
                "Next to nothing is on the picture for {} s, a line or two of tiny words on a flat ground: {}.",
                self.length(run),
                self.span(run.0, run.1)
            );
            self.weak("thin", what, run, limits);
        }
    }

    /// The first and the last frame of the stretches where every sample is so, the short ones left out.
    fn runs(&self, is_so: impl Fn(&Sample) -> bool) -> Vec<(i64, i64)> {
        let mut runs: Vec<(i64, i64)> = Vec::new();
        let mut is_open = false;
        for sample in self.samples {
            let is_one = is_so(sample);
            match runs.last_mut() {
                Some(run) if is_one && is_open => run.1 = sample.frame,
                _ if is_one => runs.push((sample.frame, sample.frame)),
                _ => {}
            }
            is_open = is_one;
        }
        runs.retain(|run| self.duration(*run) >= WEAK_FACT);
        runs
    }

    fn duration(&self, (from, to): (i64, i64)) -> f64 {
        (to + 1 - from) as f64 / self.film.fps
    }

    fn length(&self, run: (i64, i64)) -> String {
        to_fixed(self.duration(run), 1)
    }

    fn weak(&mut self, rule: &str, what: String, run: (i64, i64), (least, hard): (f64, f64)) {
        let part = self.film.part;
        let fades = round(FADES * self.film.fps) as i64;
        let is_fade = run.1 < part.start + fades || run.0 >= part.end - fades;
        let seconds = self.duration(run);
        if !is_fade && seconds >= least {
            self.find(rule, what.clone(), run, seconds >= hard);
        }
        self.tell(what);
    }

    /// Only a film that never cuts can jump. Where its footage changes it is meant to.
    fn jumps(&mut self) {
        if !self.film.intent.is_one_take {
            return;
        }
        let mut of_footage = Vec::new();
        for at in 1..self.steps.len().saturating_sub(1) {
            let step = self.steps[at];
            let beside = [self.steps[at - 1], self.steps[at + 1]];
            let calm = beside[0].min(beside[1]).max(STILL);
            let busy = beside[0].max(beside[1]);
            let is_one = step >= LEAST_JUMP && step >= TIMES * calm && step >= TIMES_BUSY * busy;
            let frame = self.samples[at + 1].frame;
            if !is_one || !self.is_joined(at - 1..at + 3) || self.is_known(frame) {
                continue;
            }
            let is_footage = self.film.cast.cuts_within(frame - 1..frame + 2)
                || is_between_footage(&self.samples[at], &self.samples[at + 1]);
            if is_footage {
                of_footage.push(self.moment(frame));
                continue;
            }
            let what = format!(
                "It cuts at {}, and it is meant to be one take.",
                self.moment(frame)
            );
            self.find("jump", what, (frame, frame), false);
        }
        if !of_footage.is_empty() {
            self.tell(format!(
                "The footage cuts at {}: cuts between shots of footage are fine in one take.",
                of_footage.join(", ")
            ));
        }
    }

    fn is_known(&self, frame: i64) -> bool {
        let at = self.seconds(frame);
        let mut found = self.facts.found.iter();
        found.any(|it| {
            let near =
                |time: Option<f64>| time.is_some_and(|time| (time - at).abs() < LONGEST_FLASH);
            it.rule == "motion:pop" && (near(it.at) || near(it.to))
        })
    }

    /// Moves of graphics that the motion blur of the export may smear.
    fn fast_moves(&mut self) {
        let mut at = 0;
        while at < self.steps.len() {
            let is_fast = |place: &usize| {
                let two = &self.samples[*place..place + 2];
                self.steps[*place] >= FAST
                    && two[1].frame == two[0].frame + 1
                    && !self.film.cast.cuts_within(two[1].frame..two[1].frame + 1)
                    && !is_between_footage(&two[0], &two[1])
            };
            let count = (at..self.steps.len()).take_while(is_fast).count();
            let move_of = (self.samples[at].frame, self.samples[at + count].frame);
            at += count + 1;
            if count < FAST_FRAMES || !self.film.cast.has_graphic(&(move_of.0..move_of.1 + 1)) {
                continue;
            }
            self.facts.fast.push(move_of);
            let what = format!(
                "A very fast move: {}, with {} % of the picture or more changing every frame.",
                self.span(move_of.0, move_of.1),
                to_fixed(FAST * 100.0, 0)
            );
            if self.film.intent.is_one_take {
                self.find("fast", what.clone(), move_of, false);
            }
            self.tell(what);
        }
    }

    fn seam(&mut self) {
        let (Some(first), Some(last)) = (self.samples.first(), self.samples.last()) else {
            return;
        };
        if !self.film.intent.is_loop || difference(first, last) < LEAST_JUMP {
            return;
        }
        let what = "It is meant to loop, but the last frame is unlike the first one.";
        let at = last.frame;
        self.tell(what.to_string());
        self.find("seam", what.to_string(), (at, at), false);
    }

    /// Whether the picture does something where the music does.
    fn landing(&mut self) {
        let Some(drop) = self.film.drop else {
            return;
        };
        let sample = |frame: i64| {
            let at = self.samples.binary_search_by_key(&frame, |it| it.frame);
            at.ok().map(|at| &self.samples[at])
        };
        let change = |from: i64, to: i64| Some(difference(sample(from)?, sample(to)?) * 100.0);
        let before = change(drop - 1 - DROP_FRAMES, drop - 1);
        let (Some(before), Some(after)) = (before, change(drop - 1, drop - 1 + DROP_FRAMES)) else {
            return;
        };
        self.tell(format!(
            "The drop is at {}: {} % of the picture changes in the {DROP_FRAMES} frames from it on, {} % in as many before it.",
            self.moment(drop),
            to_fixed(after, 1),
            to_fixed(before, 1)
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 100;
    const HEIGHT: usize = 60;
    const ONE_TAKE: Intent = Intent {
        is_one_take: true,
        is_loop: false,
        needs_hook: false,
    };

    /// From 0 to `most` and back, a step with every frame.
    fn swing(at: usize, most: usize) -> usize {
        most - (at % (2 * most)).abs_diff(most)
    }

    fn block(place: [usize; 4], ground: u8, colour: u8) -> Sample {
        blocks(&[place], ground, colour)
    }

    /// Each with its left, top, width and height.
    fn blocks(places: &[[usize; 4]], ground: u8, colour: u8) -> Sample {
        let mut grey = vec![ground; WIDTH * HEIGHT];
        for [left, top, width, height] in places {
            for row in *top..top + height {
                grey[row * WIDTH + left..][..*width].fill(220);
            }
        }
        Sample {
            frame: 0,
            colour: vec![colour; grey.len()],
            grey,
        }
    }

    /// A card on its way to and fro.
    fn moving(at: usize) -> Sample {
        block([10 + swing(at, 50), 15, 30, 30], 20, 0)
    }

    fn film(count: usize, draw: impl Fn(usize) -> Sample) -> Vec<Sample> {
        let frames = (0..count).map(|at| Sample {
            frame: at as i64,
            ..draw(at)
        });
        frames.collect()
    }

    fn facts(samples: &[Sample], intent: Intent, cast: &Cast) -> Facts {
        let film = Film {
            part: &(0..samples.len() as i64),
            fps: 30.0,
            width: WIDTH,
            intent,
            cast,
            drop: Some(60),
        };
        scan(samples, &film)
    }

    fn found(samples: &[Sample], intent: Intent) -> Vec<String> {
        let found = facts(samples, intent, &Cast::default()).found;
        let found = found.iter().map(|it| {
            let weight = if it.is_hard { "!" } else { "" };
            format!("{} {}{weight}", it.rule, it.at.unwrap())
        });
        found.collect()
    }

    #[test]
    fn a_frame_that_flashes_up_is_found_and_a_cut_is_not() {
        let mut frames = film(90, moving);
        assert_eq!(found(&frames, Intent::default()), [""; 0]);
        frames[30].grey.fill(255);
        assert_eq!(found(&frames, Intent::default()), ["motion:pop 1"]);
        let cut = |colour: u8| {
            let textured = move |mut sample: Sample| {
                let pixels = sample.grey.iter_mut().enumerate();
                let texture = |at: usize| (at * 7 % 60) as u8 * u8::from(colour > 0);
                pixels.for_each(|(at, grey)| *grey = grey.saturating_sub(100) + texture(at));
                sample
            };
            film(90, move |at| match at < 47 {
                true => textured(block([10, 10 + 3 * swing(at, 9), 20, 20], 120, colour)),
                false => textured(block([50, 10 + 3 * swing(at, 9), 40, 20], 190, colour)),
            })
        };
        assert_eq!(found(&cut(0), Intent::default()), [""; 0]);
        let jump = facts(&cut(0), ONE_TAKE, &Cast::default());
        assert!(jump.found[0].what.contains("f 47 (1.57 s)"), "{jump:?}");
        assert_eq!(found(&cut(60), ONE_TAKE), [""; 0]);
        let known = Cast {
            cuts: vec![47],
            ..Cast::default()
        };
        let of_footage = facts(&cut(0), ONE_TAKE, &known);
        assert_eq!(of_footage.found, []);
        assert!(of_footage.lines.iter().any(|it| it.contains("f 47")));
    }

    #[test]
    fn a_stretch_without_anything_to_see_is_found_and_a_fade_is_not() {
        let with = |weak: fn(usize) -> Sample, range: Range<usize>| {
            film(120, move |at| match range.contains(&at) {
                true => weak(at),
                false => moving(at),
            })
        };
        let empty = |at: usize| block([0, 0, 0, 0], 20 + (at % 2) as u8, 0);
        let tiny = |at: usize| {
            let letters = [0, 3, 6, 9, 12].map(|letter| [20 + swing(at, 9) + letter, 30, 2, 1]);
            blocks(&letters, 20, 0)
        };
        let films = |weak, range: Range<usize>| {
            let film = with(weak, range);
            [Intent::default(), ONE_TAKE].map(|intent| found(&film, intent).join(", "))
        };
        assert_eq!(films(empty, 45..60)[0], "motion:empty 1.5!");
        assert_eq!(films(empty, 100..120)[0], "");
        assert_eq!(films(empty, 45..49)[0], "");
        assert_eq!(films(tiny, 40..50)[0], "");
        assert!(films(tiny, 40..50)[1].contains("motion:thin 1.33"));
        assert!(films(tiny, 40..60)[1].contains("motion:thin 1.33!"));
        assert_eq!(films(tiny, 40..75)[0], "motion:thin 1.33");
    }

    #[test]
    fn a_late_start_is_found_and_typing_is_a_start() {
        let late = film(90, |at| moving(at.saturating_sub(40)));
        let hook = Intent {
            needs_hook: true,
            ..Intent::default()
        };
        assert_eq!(found(&late, hook), ["motion:open 0"]);
        assert_eq!(found(&late, ONE_TAKE), ["motion:open 0"]);
        assert_eq!(found(&late, Intent::default()), [""; 0]);
        let soon = film(90, |at| moving(at.saturating_sub(12)));
        assert_eq!(found(&soon, hook), [""; 0]);
        assert_eq!(found(&soon, ONE_TAKE), [""; 0]);
        let slow = film(90, |at| block([10 + swing(at, 80) / 3, 15, 30, 30], 20, 0));
        assert_eq!(found(&slow, ONE_TAKE), [""; 0]);
        let typed = film(90, |at| match at < 40 {
            true => block([10, 30, 2 + at, 6], 20, 0),
            false => moving(at),
        });
        assert!(!found(&typed, ONE_TAKE).contains(&"motion:open 0".to_string()));
    }

    #[test]
    fn a_picture_that_stands_still_for_long_is_found() {
        let stops = |after: usize| film(180, move |at| moving(at.min(after)));
        assert_eq!(found(&stops(20), Intent::default()), ["motion:hold 0.67"]);
        assert_eq!(found(&stops(100), Intent::default()), [""; 0]);
        assert_eq!(found(&stops(100), ONE_TAKE), ["motion:hold 3.33"]);
    }

    #[test]
    fn a_fast_move_of_a_graphic_has_its_frames() {
        let frames = film(90, |at| match (30..35).contains(&at) {
            true => block([(at - 30) * 17, 0, 30, HEIGHT], 20, 0),
            false => block([if at < 30 { 0 } else { 68 }, 0, 30, HEIGHT], 20, 0),
        });
        let cast = Cast {
            graphics: std::iter::once(0..90).collect(),
            ..Cast::default()
        };
        assert_eq!(facts(&frames, ONE_TAKE, &cast).fast, [(30, 34)]);
        assert_eq!(facts(&frames, ONE_TAKE, &Cast::default()).fast, []);
        assert_eq!(facts(&film(90, moving), ONE_TAKE, &cast).fast, []);
    }

    #[test]
    fn a_loop_ends_where_it_begins_and_the_drop_brings_a_change() {
        let looping = Intent {
            is_loop: true,
            ..Intent::default()
        };
        assert_eq!(found(&film(101, moving), looping), [""; 0]);
        assert_eq!(found(&film(90, moving), looping), ["motion:seam 2.97"]);
        let frames = film(90, |at| match at < 60 {
            true => moving(0),
            false => block([0, 0, WIDTH, HEIGHT], 20, 0),
        });
        let lines = facts(&frames, Intent::default(), &Cast::default()).lines;
        let drop = lines.iter().find(|line| line.starts_with("The drop"));
        assert!(drop.is_some_and(|line| line.contains("0.0 % in as many before")));
    }
}
