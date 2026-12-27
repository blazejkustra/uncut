//! What single frames can't show: a scan of small grey pictures for frames that flash up, holds,
//! nearly empty stretches and a loop that jumps, and the rows of frames around each change.

use std::ops::Range;

use uncut_compat::number::{round, to_fixed};
use uncut_protocol::agent::{Brief, Storyboard};

use super::Measured;
use crate::js::patterns_in_any_case;

pub const MOST_STRIPS: usize = 6;
const STRIP_FRAMES: i64 = 6;
/// Seconds between the frames of a strip.
const STRIP_STEP: f64 = 1.0 / 12.0;
const MOST_SCANNED: i64 = 240;
/// Frames that are scanned on each side of a change.
const AROUND: i64 = 5;
/// Seconds between two frames of the rest at most.
const SAMPLED: f64 = 0.15;

/// The least mean difference of something that jumps, from 0 to 1.
const LEAST_JUMP: f64 = 0.03;
/// A frame that flashes up differs so much more from its neighbours than they do from each other.
const TIMES: f64 = 3.0;
const LONGEST_FLASH: f64 = 0.05;
const STILL: f64 = 0.0015;
const HOLD: f64 = 1.0;
const LONGEST_STILL: f64 = 4.0;
/// Grey levels that a mark differs from the ground at least, and the share of the picture that
/// marks take in an empty one.
const MARK: u8 = 12;
const EMPTY_SHARE: f64 = 0.015;
const EMPTY_FINDING: f64 = 0.2;
const EMPTY_BLOCKER: f64 = 1.0 / 3.0;
/// Seconds at both ends of a film where it may fade.
const FADES: f64 = 1.0;
const MOST_LINES: usize = 12;

patterns_in_any_case! {
    ONE_TAKE = r"\b(?:one|single)[- ]take\b|\boner\b|\b(?:one|single) (?:continuous|unbroken) (?:shot|take|move|camera move)\b|\bcontinuous (?:shot|take)\b|\b(?:no|zero|without(?: any)?) (?:hard )?cuts?\b";
    LOOPS = r"\bseamless(?:ly)? (?:loop|looping|loops|repeat)s?\b|\bloops? (?:seamlessly|forever|endlessly|perfectly|smoothly)\b|\b(?:looping|loopable|looped|infinite|endless) (?:video|gif|animation|clip|film|background|bg|reel)\b|\b(?:make|let|have) (?:it|the (?:film|video|animation)) loop\b|\b(?:as|into) a (?:seamless |perfect )?loop\b";
    NEGATED = r"\b(?:not|no need|needn't|isn't|aren't|don't|doesn't|do not|does not|instead of|rather than|avoid)\b[^.;!?\n]{0,30}$";
}

/// What the film is meant to be, as far as its motion is concerned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Intent {
    /// It never cuts and never rests.
    pub is_one_take: bool,
    pub is_loop: bool,
}

impl Intent {
    pub fn of(brief: Option<&Brief>, skills: &[String], request: &str) -> Self {
        let of_brief = brief.map(|brief| {
            let notes = brief.notes.as_deref().unwrap_or_default();
            format!("{}\n{}\n{notes}", brief.film, brief.visual)
        });
        let of_brief = of_brief.unwrap_or_default();
        Self {
            is_one_take: skills.iter().any(|skill| skill == "motion-film")
                || asks(&ONE_TAKE, request)
                || asks(&ONE_TAKE, &of_brief),
            is_loop: asks(&LOOPS, request),
        }
    }
}

fn asks(pattern: &uncut_compat::pattern::Regex, text: &str) -> bool {
    let mut clauses = text.split(['.', ';', '!', '?', '\n']);
    clauses.any(|clause| {
        let found = pattern.find(clause);
        found.is_some_and(|found| !NEGATED.is_match(&clause[..found.start()]))
    })
}

/// A moment where the picture is expected to change.
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub frame: i64,
    pub label: String,
}

/// The beginnings of the shots, or a moment every 2 seconds. The first and the last always.
pub fn anchors(storyboard: Option<&Storyboard>, part: &Range<i64>, fps: f64) -> Vec<Anchor> {
    let beats = storyboard.iter().flat_map(|storyboard| &storyboard.beats);
    let beats = beats.enumerate().map(|(number, beat)| Anchor {
        frame: part.start + round(beat.start * fps) as i64,
        label: format!("shot {} {}", number + 1, beat.title),
    });
    let mut all: Vec<_> = beats.filter(|it| part.contains(&it.frame)).collect();
    if all.is_empty() {
        let every = (round(2.0 * fps) as usize).max(1);
        let frames = part.clone().step_by(every);
        all.extend(frames.map(|frame| Anchor {
            frame,
            label: "a moment".to_string(),
        }));
    }
    all.sort_by_key(|it| it.frame);
    all.dedup_by_key(|it| it.frame);
    let last = all.len().saturating_sub(1);
    if all.len() <= MOST_STRIPS {
        return all;
    }
    let picked = (0..MOST_STRIPS).map(|place| all[place * last / (MOST_STRIPS - 1)].clone());
    picked.collect()
}

/// The frames of the row around each moment: two before it, the rest from it on.
pub fn strips(anchors: &[Anchor], part: &Range<i64>, fps: f64) -> Vec<(String, Vec<i64>)> {
    let step = (round(STRIP_STEP * fps) as i64).max(1);
    let strip = |anchor: &Anchor| {
        let first = (anchor.frame - 2 * step).min(part.end - 1 - (STRIP_FRAMES - 1) * step);
        let first = first.max(part.start);
        let frames = (0..STRIP_FRAMES).map(|place| first + place * step);
        let frames = frames.filter(|frame| part.contains(frame)).collect();
        (anchor.label.clone(), frames)
    };
    anchors.iter().map(strip).collect()
}

/// Every frame of a short film. Otherwise those around the changes, and the rest now and then.
pub fn scan_frames(anchors: &[Anchor], part: &Range<i64>, fps: f64) -> Vec<i64> {
    let length = part.end - part.start;
    if length <= MOST_SCANNED {
        return part.clone().collect();
    }
    let mut frames = vec![part.start, part.start + 1, part.end - 2, part.end - 1];
    let around = |anchor: &Anchor| anchor.frame - AROUND..=anchor.frame + AROUND;
    frames.extend(anchors.iter().flat_map(around));
    let left = (MOST_SCANNED - frames.len() as i64).max(8);
    let every = (round(SAMPLED * fps) as i64).max(length / left + 1);
    frames.extend(part.clone().step_by(every as usize));
    frames.retain(|frame| part.contains(frame));
    frames.sort_unstable();
    frames.dedup();
    frames
}

/// A small grey picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub frame: i64,
    pub grey: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// For the critic.
    pub lines: Vec<String>,
    pub found: Vec<Measured>,
}

/// `samples` in the order of their frames.
pub fn scan(
    samples: &[Sample],
    width: usize,
    part: &Range<i64>,
    fps: f64,
    intent: Intent,
) -> Facts {
    let mut scan = Scan {
        samples,
        width,
        part,
        fps,
        intent,
        facts: Facts::default(),
    };
    if samples.len() > 1 {
        let shown = samples.len();
        let count = part.end - part.start;
        scan.facts
            .lines
            .push(format!("Uncut compared {shown} of {count} frames."));
        scan.flashes();
        scan.holds();
        scan.empty();
        scan.seam();
        scan.cuts();
    }
    scan.facts.lines.truncate(MOST_LINES);
    scan.facts
}

struct Scan<'a> {
    samples: &'a [Sample],
    width: usize,
    part: &'a Range<i64>,
    fps: f64,
    intent: Intent,
    facts: Facts,
}

impl Scan<'_> {
    fn seconds(&self, frame: i64) -> f64 {
        round(frame as f64 / self.fps * 100.0) / 100.0
    }

    fn span(&self, from: i64, to: i64) -> String {
        let clock = |frame| to_fixed(self.seconds(frame), 2);
        format!("f {from} to f {to} ({} to {} s)", clock(from), clock(to))
    }

    fn find(&mut self, rule: &str, what: String, (from, to): (i64, i64), is_hard: bool) {
        let kind = if is_hard { "blank" } else { "motion" };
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

    /// Frames unlike those on both sides, which are like each other.
    fn flashes(&mut self) {
        let longest = ((LONGEST_FLASH * self.fps) as usize).max(1);
        let mut at = 1;
        while at + 1 < self.samples.len() {
            let found = (1..=longest).find(|length| self.is_flash(at, *length));
            if let Some(length) = found {
                let (from, to) = (self.samples[at].frame, self.samples[at + length - 1].frame);
                let what = match length {
                    1 => "One frame flashes up that is unlike the frames around it.".to_string(),
                    _ => {
                        format!("{length} frames flash up that are unlike the frames around them.")
                    }
                };
                self.find("pop", what, (from, to), false);
                at += length;
            }
            at += 1;
        }
    }

    fn is_flash(&self, at: usize, length: usize) -> bool {
        let Some(run) = self.samples.get(at - 1..=at + length) else {
            return false;
        };
        let is_joined = run.windows(2).all(|two| two[1].frame == two[0].frame + 1);
        if !is_joined {
            return false;
        }
        let (before, after) = (&run[0], &run[length + 1]);
        let back = difference(before, after);
        let least = LEAST_JUMP.max(TIMES * back);
        difference(before, &run[1]) >= least && difference(&run[length], after) >= least
    }

    fn holds(&mut self) {
        let mut start = 0;
        for at in 1..=self.samples.len() {
            let goes_on = at < self.samples.len()
                && difference(&self.samples[start], &self.samples[at]) < STILL;
            if goes_on {
                continue;
            }
            let (from, to) = (self.samples[start].frame, self.samples[at - 1].frame);
            let seconds = (to - from) as f64 / self.fps;
            if seconds > HOLD {
                let length = to_fixed(seconds, 1);
                let line = format!("Nothing moves for {length} s: {}.", self.span(from, to));
                self.facts.lines.push(line);
            }
            if self.intent.is_one_take && seconds > HOLD || seconds > LONGEST_STILL {
                let what = format!("Nothing moves for {} s.", to_fixed(seconds, 1));
                self.find("hold", what, (from, to), false);
            }
            start = at;
        }
    }

    fn empty(&mut self) {
        let empty: Vec<_> = self
            .samples
            .iter()
            .map(|it| it.is_empty(self.width))
            .collect();
        let mut at = 0;
        while at < empty.len() {
            let length = empty[at..].iter().take_while(|is_empty| **is_empty).count();
            if length == 0 {
                at += 1;
                continue;
            }
            let from = self.samples[at].frame;
            let to = self.samples[at + length - 1].frame;
            at += length;
            let fades = round(FADES * self.fps) as i64;
            let is_fade = to < self.part.start + fades || from >= self.part.end - fades;
            let seconds = (to + 1 - from) as f64 / self.fps;
            if seconds < EMPTY_FINDING {
                continue;
            }
            let line = format!("Nearly empty frames: {}.", self.span(from, to));
            self.facts.lines.push(line);
            if !is_fade {
                let what = format!("The picture is empty for {} s.", to_fixed(seconds, 1));
                let is_hard = seconds >= EMPTY_BLOCKER;
                self.find("empty", what, (from, to), is_hard);
            }
        }
    }

    fn seam(&mut self) {
        let (Some(first), Some(last)) = (self.samples.first(), self.samples.last()) else {
            return;
        };
        if !self.intent.is_loop || difference(first, last) < LEAST_JUMP {
            return;
        }
        let what = "It is meant to loop, but the last frame is unlike the first one.";
        let at = last.frame;
        self.facts.lines.push(what.to_string());
        self.find("seam", what.to_string(), (at, at), false);
    }

    /// Only a film that never cuts can have one where it shouldn't.
    fn cuts(&mut self) {
        if !self.intent.is_one_take {
            return;
        }
        for at in 1..self.samples.len().saturating_sub(2) {
            let run = &self.samples[at - 1..=at + 2];
            let is_joined = run.windows(2).all(|two| two[1].frame == two[0].frame + 1);
            let step = difference(&run[1], &run[2]);
            let beside = difference(&run[0], &run[1]).max(difference(&run[2], &run[3]));
            let frame = run[2].frame;
            if is_joined && step >= LEAST_JUMP && step >= TIMES * beside && !self.is_known(frame) {
                let what = "It cuts here, and it is meant to be one take.".to_string();
                self.find("jump", what, (frame, frame), false);
            }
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
}

impl Sample {
    /// Whether nearly all of it is like its edges, with a speck or a cursor at most.
    fn is_empty(&self, width: usize) -> bool {
        if width == 0 || self.grey.len() < width {
            return false;
        }
        let rows = self.grey.chunks_exact(width);
        let mut edge: Vec<_> = rows.flat_map(|row| [row[0], row[width - 1]]).collect();
        edge.extend(&self.grey[..width]);
        edge.extend(&self.grey[self.grey.len() - width..]);
        edge.sort_unstable();
        let ground = edge[edge.len() / 2];
        let marks = self.grey.iter().filter(|it| it.abs_diff(ground) > MARK);
        marks.count() as f64 <= EMPTY_SHARE * self.grey.len() as f64
    }
}

/// The mean, from 0 to 1.
fn difference(one: &Sample, other: &Sample) -> f64 {
    let pairs = one.grey.iter().zip(&other.grey);
    let sum: u64 = pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum();
    sum as f64 / (one.grey.len().max(1) as f64 * 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: usize = 20;

    /// A block that stands `place` pixels in.
    fn picture(place: usize, ground: u8) -> Vec<u8> {
        let mut grey = vec![ground; WIDTH * 10];
        for row in 2..8 {
            for column in place..place + 6 {
                grey[row * WIDTH + column] = 220;
            }
        }
        grey
    }

    fn facts(frames: impl IntoIterator<Item = Vec<u8>>, intent: Intent) -> Vec<String> {
        let samples = frames.into_iter().zip(0..);
        let samples: Vec<_> = samples
            .map(|(grey, frame)| Sample { frame, grey })
            .collect();
        let part = 0..samples.len() as i64;
        let found = scan(&samples, WIDTH, &part, 30.0, intent).found;
        found
            .iter()
            .map(|it| {
                format!(
                    "{} {}{}",
                    it.rule,
                    it.at.unwrap(),
                    if it.is_hard { "!" } else { "" }
                )
            })
            .collect()
    }

    #[test]
    fn a_frame_that_flashes_up_is_found_and_a_cut_is_not() {
        let mut frames: Vec<_> = (0..60).map(|at| picture(at / 6, 20)).collect();
        assert_eq!(facts(frames.clone(), Intent::default()), [""; 0]);
        frames[30] = vec![255; WIDTH * 10];
        assert_eq!(facts(frames, Intent::default()), ["motion:pop 1"]);
        let cut = (0..60).map(|at| picture(4, if at < 30 { 20 } else { 120 }));
        assert_eq!(facts(cut.clone(), Intent::default()), [""; 0]);
        let one_take = Intent {
            is_one_take: true,
            is_loop: false,
        };
        assert_eq!(facts(cut, one_take), ["motion:jump 1"]);
    }

    #[test]
    fn an_empty_stretch_fails_the_round_and_a_fade_at_the_end_does_not() {
        let empty = |at: usize| vec![20 + (at % 2) as u8; WIDTH * 10];
        let shown = |range: Range<usize>| {
            (0..120).map(move |at| match range.contains(&at) {
                true => empty(at),
                false => picture(at % 12, 20),
            })
        };
        assert_eq!(
            facts(shown(45..60), Intent::default()),
            ["motion:empty 1.5!"]
        );
        assert_eq!(facts(shown(100..120), Intent::default()), [""; 0]);
    }

    #[test]
    fn a_loop_and_one_take_are_what_the_user_asks_for() {
        let intent = |request: &str| Intent::of(None, &[], request);
        assert!(intent("Make it loop, in one take").is_loop);
        assert!(intent("Make it loop, in one take").is_one_take);
        assert_eq!(
            intent("Not one take. Show the feedback loop."),
            Intent::default()
        );
    }

    #[test]
    fn a_long_film_is_scanned_around_its_changes() {
        let part = 0..3000;
        let anchors = anchors(None, &part, 30.0);
        assert_eq!((anchors.len(), anchors[0].frame), (MOST_STRIPS, 0));
        let frames = scan_frames(&anchors, &part, 30.0);
        assert!(frames.len() <= 250 && frames.is_sorted());
        let around = anchors[2].frame - AROUND..=anchors[2].frame + AROUND;
        assert!(around.into_iter().all(|frame| frames.contains(&frame)));
        let strips = strips(&anchors, &part, 30.0);
        assert!(strips.iter().all(|(_, frames)| frames.len() == 6));
        assert_eq!(strips[5].1.last(), Some(&2949));
    }
}
