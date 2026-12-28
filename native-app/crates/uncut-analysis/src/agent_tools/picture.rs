//! What `media_analyze` and `media_rank` say of the picture.

use serde_json::{Value, json};

use super::shape::{Fields, Frames, Range, Toward, list_in, number_in, to_hundredth};
use crate::loudness::to_millisecond;
use crate::scores::{
    BestStretch, Scores, USUAL_STRETCH, best_stretch, mean_scores, scores_of, shots_in, take_scores,
};

const MOST_SECONDS: usize = 600;
const MOST_CUTS: usize = 200;

pub(super) const NOTE: &str = "Scores are 0–1, higher is better. stability: no camera shake (shake left after removing smooth pans; shakePercent is its RMS size in % of the frame width). sharpness: in focus, not blurred (from the edge width, blur). exposure: neither too dark nor too bright, little clipping. frozen: share of it where the picture doesn't change. cleanScore combines them (sharpness weighs most, since blur can't be fixed; shake can be stabilised). Cuts are where a new shot starts: frame is its first project frame of the media (use it as in). drops are gaps in the recording (dropped frames; the picture jumps at frame), not cuts: avoid a clip across one. best is the cleanest stretch inside one shot, crossing no drop. stretches group seconds into good (≥ 0.7), fair and poor; perSecond lists each second from firstSecond (null: no frames in that second). Frames are project frames of the media; seconds are media time.";

pub(super) fn picture(
    study: &Value,
    is_cached: bool,
    frames: Frames,
    range: Option<Range>,
) -> Value {
    let told = Fields::done(is_cached);
    if study["hasVideo"] != true {
        let note = "This media has no picture, so there's nothing to measure.";
        return told.with("hasVideo", false).with("note", note).into();
    }
    let seconds = Seconds::of(study, frames, range);
    let best = best_stretch(study, USUAL_STRETCH);
    let is_in = |mark: &&Value| frames.is_in(number_in(mark, "time"), range);
    let cuts: Vec<_> = list_in(study, "cuts").iter().filter(is_in).collect();
    let drops = list_in(study, "drops").iter().filter(is_in);
    told.with("hasVideo", true)
        .maybe("seconds", study.get("seconds").cloned())
        .maybe("sourceFps", study.get("fps").cloned())
        .and(told_scores(&take_scores(study)))
        .with("measures", measures(study))
        .maybe("best", best.map(|best| told_best(&best, frames)))
        .with("shots", shots_in(study).len())
        .with("cuts", told_cuts(study, &cuts, frames))
        .maybe("dissolves", told_dissolves(study, frames, range))
        .with("frozen", told_frozen(study, frames, range))
        .with(
            "drops",
            drops
                .take(MOST_CUTS)
                .map(|drop| {
                    json!({
                        "frame": frames.at(number_in(drop, "time"), Toward::Later),
                        "seconds": drop["time"],
                        "missingSeconds": drop["missing"],
                    })
                })
                .collect::<Value>(),
        )
        .with("stretches", seconds.stretches(frames))
        .with("perSecond", seconds.each())
        .into()
}

/// The middle of each.
fn told_dissolves(study: &Value, frames: Frames, range: Option<Range>) -> Option<Value> {
    let marks = list_in(study, "dissolves").iter();
    let marks = marks.filter(|mark| frames.is_in(number_in(mark, "time"), range));
    let told = marks.take(MOST_CUTS).map(|mark| {
        let seconds = number_in(mark, "time");
        json!({ "frame": frames.at(seconds, Toward::Later), "seconds": mark["time"] })
    });
    let told: Vec<Value> = told.collect();
    (!told.is_empty()).then(|| told.into())
}

fn told_scores(scores: &Scores) -> Value {
    json!({
        "cleanScore": scores.clean,
        "stability": scores.steady,
        "sharpness": scores.sharp,
        "exposure": scores.exposure,
        "frozen": scores.frozen,
    })
}

fn told_best(best: &BestStretch, frames: Frames) -> Fields {
    Fields::new()
        .with("start", frames.at(best.start, Toward::Later))
        .with("end", frames.at(best.end, Toward::Earlier))
        .with("startSeconds", best.start)
        .with("endSeconds", best.end)
        .and(told_scores(&best.scores))
}

fn told_cuts(study: &Value, cuts: &[&Value], frames: Frames) -> Fields {
    let count = cuts.len();
    let list = cuts.iter().take(MOST_CUTS).map(|cut| {
        json!({
            "frame": frames.at(number_in(cut, "time"), Toward::Later),
            "seconds": cut["time"],
            "score": cut["score"],
        })
    });
    let truncated = (count > MOST_CUTS)
        .then(|| format!("Only the first {MOST_CUTS} of {count}; pass range for the rest."));
    Fields::new()
        .maybe("threshold", study.get("cutThreshold").cloned())
        .with("count", count)
        .with("list", list.collect::<Value>())
        .maybe("truncated", truncated)
}

fn told_frozen(study: &Value, frames: Frames, range: Option<Range>) -> Value {
    let stretches = list_in(study, "frozen").iter();
    let stretches = stretches.map(|frozen| (number_in(frozen, "start"), number_in(frozen, "end")));
    stretches
        .filter(|(start, end)| frames.overlap(*start, *end, range))
        .map(|(start, end)| stretch(start, end, frames))
        .collect()
}

fn stretch(start: f64, end: f64, frames: Frames) -> Value {
    json!({
        "start": frames.at(start, Toward::Later),
        "end": frames.at(end, Toward::Earlier),
        "startSeconds": start,
        "endSeconds": end,
    })
}

/// What was measured, as a mean over all frames.
fn measures(study: &Value) -> Value {
    let windows = list_in(study, "windows");
    let mean = |key: &str| {
        let (mut sum, mut count) = (0.0, 0.0);
        for window in windows {
            if let Some(value) = window[key].as_f64() {
                sum += value * number_in(window, "frames");
                count += number_in(window, "frames");
            }
        }
        (count != 0.0).then(|| sum / count)
    };
    json!({
        "shakePercent": mean("jitter").map(|shake| to_millisecond(shake * 100.0)),
        "panPerSecond": mean("motion").map(to_millisecond),
        "blur": mean("blur").map(to_hundredth),
        "brightness": mean("brightness").map(to_hundredth),
    })
}

fn quality(clean: f64) -> &'static str {
    match clean {
        clean if clean >= 0.7 => "good",
        clean if clean >= 0.4 => "fair",
        _ => "poor",
    }
}

/// The seconds that are listed one by one.
struct Seconds {
    windows: Vec<Value>,
    scores: Vec<Scores>,
    first: f64,
    /// With those that have no picture.
    count: usize,
    shown: usize,
}

impl Seconds {
    fn of(study: &Value, frames: Frames, range: Option<Range>) -> Self {
        let windows = list_in(study, "windows").iter();
        let is_in = |window: &&Value| {
            frames.overlap(number_in(window, "start"), number_in(window, "end"), range)
        };
        let mut windows: Vec<_> = windows.filter(is_in).cloned().collect();
        let start = |window: Option<&Value>| window.map(|window| number_in(window, "start"));
        let first = start(windows.first()).unwrap_or(0.0);
        let last = start(windows.last()).unwrap_or(-1.0);
        let count = (last - first + 1.0).max(0.0) as usize;
        let shown = count.min(MOST_SECONDS);
        windows.retain(|window| number_in(window, "start") < first + shown as f64);
        Self {
            scores: windows.iter().map(scores_of).collect(),
            windows,
            first,
            count,
            shown,
        }
    }

    fn each(&self) -> Fields {
        let place = |window: &Value| (number_in(window, "start") - self.first) as usize;
        let list = |value: &dyn Fn(usize) -> Option<f64>| {
            let mut list = vec![Value::Null; self.shown];
            for (index, window) in self.windows.iter().enumerate() {
                if let Some(slot) = list.get_mut(place(window)) {
                    *slot = value(index).map(to_hundredth).into();
                }
            }
            Value::Array(list)
        };
        let truncated = (self.count > self.shown).then(|| {
            let (shown, count) = (self.shown, self.count);
            format!("Only {shown} of {count} seconds; pass range for the rest.")
        });
        Fields::new()
            .with("firstSecond", self.first)
            .with("cleanScore", list(&|index| Some(self.scores[index].clean)))
            .with("stability", list(&|index| self.scores[index].steady))
            .with("sharpness", list(&|index| self.scores[index].sharp))
            .with("exposure", list(&|index| Some(self.scores[index].exposure)))
            .with(
                "panPerSecond",
                list(&|index| self.windows[index]["motion"].as_f64()),
            )
            .maybe("truncated", truncated)
    }

    /// Seconds in a row that are about as good.
    fn stretches(&self, frames: Frames) -> Value {
        let is_same = |index: usize, first: usize| {
            let start = |index: usize| number_in(&self.windows[index], "start");
            start(index) == start(index - 1) + 1.0
                && quality(self.scores[index].clean) == quality(self.scores[first].clean)
        };
        let mut stretches = Vec::new();
        let mut first = 0;
        for index in 1..=self.windows.len() {
            if index < self.windows.len() && is_same(index, first) {
                continue;
            }
            let part = &self.windows[first..index];
            let start = number_in(&part[0], "start");
            let end = number_in(&part[part.len() - 1], "end");
            let told = Fields::new()
                .and(stretch(start, end, frames))
                .with("quality", quality(self.scores[first].clean))
                .with("cleanScore", mean_scores(part).clean);
            stretches.push(told.into());
            first = index;
        }
        Value::Array(stretches)
    }
}

/// What `media_rank` says of one take.
pub(super) fn take(
    study: &Value,
    is_cached: bool,
    scores: &Scores,
    best: Option<&BestStretch>,
    frames: Frames,
) -> Fields {
    Fields::new()
        .with("cached", is_cached)
        .maybe("seconds", study.get("seconds").cloned())
        .and(told_scores(scores))
        .with("measures", measures(study))
        .with("shots", shots_in(study).len())
        .with("drops", list_in(study, "drops").len())
        .maybe("best", best.map(|best| told_best(best, frames)))
}
