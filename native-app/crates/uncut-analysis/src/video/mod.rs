//! One pass over the picture of a file: where it's cut, where it's frozen or has gaps, how blurred
//! it is, how bright, and how the camera moves.
//!
//! ffmpeg finds the cuts, the blur and the frozen stretches in a small grey picture, and hands
//! every frame over smaller still, which is enough for the camera's motion and the brightness.

mod correlator;
mod dissolves;
mod log;
mod pushes;
mod windows;

use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_core::transcript::Stretch;
use uncut_media::tools::{Tools, follow};

use self::correlator::{Correlator, Grey, Motion};
use self::dissolves::{Dissolves, Jump};
use self::log::{Cut, Shape, VideoLog};
use self::pushes::pushes;
use self::windows::{Light, Sample, rounded, windows_of};
use crate::job::{AnalysisError, Job, time_limit};
use crate::messages::{is_no_stream, out_time_in, unreadable};
use crate::scores::shot_starts;

const LEAST_LIMIT: Duration = Duration::from_secs(60 * 60);
/// The width ffmpeg's filters work at.
const FILTER_WIDTH: usize = 320;
/// Frames come at this size: the picture covers it and is cropped around its centre.
const WIDTH: usize = 128;
const HEIGHT: usize = 72;
/// How different a frame has to be to start a new shot, from 0 to 100.
const CUT_THRESHOLD: f64 = 10.0;
/// ffmpeg also finds cuts in fast pans. A cut counts when the frame doesn't look like the one before
/// moved aside, or when ffmpeg is this sure.
const CUT_LIKENESS: f64 = 0.4;
const CUT_SURE: f64 = 40.0;
/// Frames this close, in dB, are frozen when they stay so for this many seconds.
const FREEZE_DB: f64 = -60.0;
const LEAST_FREEZE: f64 = 0.5;
/// A gap longer than this many frames means that frames are missing.
const GAP: f64 = 2.5;
/// ffmpeg and the look at the frames may place one cut this many frames apart.
const SAME_CUT: usize = 2;
/// What looks like a dissolve this many frames beside a cut is the cut. At the ends of a file it's
/// the file that begins or ends.
const BESIDE_CUT: usize = 6;
/// A push whose middle is this many frames beside a dissolve is that dissolve.
const BESIDE_PUSH: usize = 15;
/// The seconds around a part that are looked at too, for the cuts and dissolves at its ends.
const AROUND: f64 = 2.0;
/// Two frames less alike than this don't match.
const LEAST_LIKENESS: f64 = 0.04;

fn without_picture() -> Value {
    json!({ "hasVideo": false })
}

/// The cuts, the frozen stretches and the measurements of the first picture of a file that isn't a
/// cover.
pub fn study_picture(path: &Path, job: &mut Job) -> Result<Value, AnalysisError> {
    study_part(path, &[], job)
}

/// The seconds at which shots start inside a part of a video, without studying the rest of it.
pub fn find_shots(path: &Path, part: Range<f64>, job: &mut Job) -> Result<Vec<f64>, AnalysisError> {
    let from = (part.start - AROUND).max(0.0);
    let length = part.end + AROUND - from;
    let options = [
        "-ss".into(),
        from.to_string(),
        "-t".into(),
        length.to_string(),
    ];
    let options: Vec<&str> = options.iter().map(String::as_str).collect();
    let mut job = Job {
        tools: job.tools,
        reins: job.reins.clone(),
        seconds: Some(length),
        on_progress: &mut *job.on_progress,
    };
    let study = study_part(path, &options, &mut job)?;
    let starts = shot_starts(&study).into_iter().map(|start| from + start);
    Ok(starts.filter(|start| part.contains(start)).collect())
}

fn study_part(path: &Path, part: &[&str], job: &mut Job) -> Result<Value, AnalysisError> {
    let options = [part, hardware_options(job.tools)].concat();
    let mut command = job.tools.ffmpeg_measuring(path, &options)?;
    command.args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf", &graph()]);
    command.args(["-fps_mode", "passthrough", "-f", "rawvideo"]);
    command.args(["-pix_fmt", "gray", "pipe:1"]);

    let mut log = VideoLog::default();
    let mut frames = Frames::new();
    let reins = job.reins(time_limit(LEAST_LIMIT, job.seconds));
    let ended = follow(
        command,
        &reins,
        &mut |bytes| frames.add(bytes),
        &mut |line| {
            log.read(line);
            if let Some(seconds) = out_time_in(line) {
                job.has_reached(seconds, log.length);
            }
        },
    )?;
    if ended.code != 0 {
        return if is_no_stream(&ended.messages) {
            Ok(without_picture())
        } else {
            let why = unreadable("picture", ended.code, &ended.messages);
            Err(AnalysisError::Failed(why))
        };
    }
    if frames.seen.is_empty() {
        return Ok(without_picture());
    }
    Ok(summed_up(frames, log, job.seconds))
}

fn hardware_options(tools: &Tools) -> &'static [&'static str] {
    if cfg!(target_os = "macos") && tools.ffmpeg_lists("-hwaccels", "videotoolbox") {
        &["-hwaccel", "videotoolbox"]
    } else {
        &[]
    }
}

fn graph() -> String {
    [
        format!("scale={FILTER_WIDTH}:-2:flags=fast_bilinear"),
        "format=gray".to_owned(),
        format!("scdet=threshold={CUT_THRESHOLD}"),
        format!("freezedetect=n={FREEZE_DB}dB:d={LEAST_FREEZE}"),
        "blurdetect".to_owned(),
        "metadata=mode=print:key=lavfi.blur".to_owned(),
        format!("scale={WIDTH}:{HEIGHT}:force_original_aspect_ratio=increase:flags=area"),
        format!("crop={WIDTH}:{HEIGHT}"),
    ]
    .join(",")
}

struct Seen {
    light: Light,
    motion: Option<Motion>,
}

/// Looks at every frame of a picture that comes in pieces.
struct Frames {
    correlator: Correlator,
    dissolves: Dissolves,
    part: Vec<u8>,
    seen: Vec<Seen>,
}

impl Frames {
    fn new() -> Self {
        Self {
            correlator: Correlator::new(),
            dissolves: Dissolves::default(),
            part: Vec::with_capacity(WIDTH * HEIGHT),
            seen: Vec::new(),
        }
    }

    fn add(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let missing = WIDTH * HEIGHT - self.part.len();
            let (now, later) = bytes.split_at(missing.min(bytes.len()));
            self.part.extend_from_slice(now);
            bytes = later;
            if self.part.len() == WIDTH * HEIGHT {
                self.look();
                self.part.clear();
            }
        }
    }

    fn look(&mut self) {
        let motion = self.correlator.add(&Grey {
            pixels: &self.part,
            width: WIDTH,
            height: HEIGHT,
        });
        self.dissolves.add(&self.part);
        self.seen.push(Seen {
            light: Light::of(&self.part),
            motion,
        });
    }
}

/// Frames that are missing before a frame.
struct Drop {
    frame: usize,
    seconds: f64,
    missing: f64,
}

fn drops_in(times: &[f64], frame_length: f64) -> Vec<Drop> {
    let gaps: Vec<f64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let mut sorted: Vec<f64> = gaps.iter().copied().filter(|gap| *gap > 0.0).collect();
    sorted.sort_by(f64::total_cmp);
    let typical = sorted
        .get(sorted.len() / 2)
        .copied()
        .unwrap_or(frame_length);
    let is_drop = |gap: &f64| typical > 0.0 && *gap > GAP * typical;
    gaps.iter()
        .enumerate()
        .filter(|(_, gap)| is_drop(gap))
        .map(|(index, gap)| Drop {
            frame: index + 1,
            seconds: times[index + 1],
            missing: gap - typical,
        })
        .collect()
}

/// The frame whose time is the closest.
fn nearest(times: &[f64], seconds: f64) -> usize {
    let after = times.partition_point(|time| *time < seconds);
    let after = after.min(times.len() - 1);
    let is_before_nearer =
        after > 0 && (times[after - 1] - seconds).abs() <= (times[after] - seconds).abs();
    after - usize::from(is_before_nearer)
}

/// The width of the whole picture in the pixels of the frames, which it covers.
fn covering_width(shape: Option<Shape>) -> f64 {
    let is_whole = |shape: &Shape| shape.width > 0.0 && shape.height > 0.0;
    let width = shape
        .filter(is_whole)
        .map_or(0.0, |shape| HEIGHT as f64 * shape.width / shape.height);
    width.max(WIDTH as f64)
}

fn summed_up(frames: Frames, mut log: VideoLog, length: Option<f64>) -> Value {
    let seen = frames.seen;
    let (jumps, dissolves) = frames.dissolves.found();
    let count = seen.len();
    let length = length.or(log.length).unwrap_or(count as f64 / 30.0);
    let step = length / count as f64;
    let times = log.times(count, step);
    let (first, last) = (times[0], times[count - 1]);
    let frame_length = if count > 1 {
        (last - first) / (count - 1) as f64
    } else {
        step
    };
    let end = (last + frame_length).max(log.reached);
    log.close_freeze(end);

    let drops = drops_in(&times, frame_length);
    let mut breaks: HashSet<usize> = drops.iter().map(|drop| drop.frame).collect();
    let mut cuts: Vec<Cut> = log
        .cuts
        .iter()
        .copied()
        .filter(|cut| {
            let frame = nearest(&times, cut.seconds);
            let likeness = seen[frame].motion.map_or(0.0, |motion| motion.likeness);
            !breaks.contains(&frame) && (cut.score >= CUT_SURE || likeness < CUT_LIKENESS)
        })
        .collect();
    let cut_at = |cut: &Cut| nearest(&times, rounded(cut.seconds, 4));
    breaks.extend(cuts.iter().map(cut_at));
    let is_known = |frame: usize| breaks.iter().any(|cut| cut.abs_diff(frame) <= SAME_CUT);
    let missed: Vec<Jump> = jumps
        .into_iter()
        .filter(|jump| !is_known(jump.frame))
        .collect();
    breaks.extend(missed.iter().map(|jump| jump.frame));
    cuts.extend(missed.iter().map(|jump| Cut {
        seconds: times[jump.frame],
        score: jump.score,
    }));
    cuts.sort_by(|one, other| one.seconds.total_cmp(&other.seconds));
    let moves: Vec<Option<Motion>> = seen
        .iter()
        .enumerate()
        .map(|(frame, seen)| {
            let motion = seen.motion.filter(|_| !breaks.contains(&frame));
            motion.filter(|motion| motion.likeness >= LEAST_LIKENESS)
        })
        .collect();
    let mut pushed = pushes(&moves, &times);
    pushed.retain(|frame| {
        let mut changes = dissolves.iter();
        changes.all(|other| other.abs_diff(*frame) > BESIDE_PUSH)
    });
    let mut dissolves = [dissolves, pushed].concat();
    dissolves.sort_unstable();
    let dissolves = dissolves
        .into_iter()
        .filter(|frame| (BESIDE_CUT + 1..seen.len().saturating_sub(BESIDE_CUT)).contains(frame))
        .filter(|frame| breaks.iter().all(|cut| cut.abs_diff(*frame) > BESIDE_CUT));

    let samples: Vec<Sample> = seen
        .iter()
        .zip(&times)
        .enumerate()
        .map(|(frame, (seen, time))| Sample {
            seconds: *time,
            motion: moves[frame],
            blur: log.blur(frame),
            light: seen.light,
        })
        .collect();
    let frozen: Vec<Stretch> = log
        .frozen
        .iter()
        .map(|part| Stretch::new(rounded(part.start, 4), rounded(part.end.min(end), 4)))
        .filter(|part| part.end > part.start)
        .collect();
    let windows = windows_of(&samples, &frozen, covering_width(log.shape), end);
    let rate = count as f64 / (end - first).max(1e-6);
    json!({
        "hasVideo": true,
        "seconds": number(rounded(end, 3)),
        "frames": count,
        "fps": number(rounded(rate, 3)),
        "cutThreshold": number(CUT_THRESHOLD),
        "cuts": cuts.iter().map(|cut| json!({
            "time": number(rounded(cut.seconds, 4)),
            "score": number(rounded(cut.score, 2)),
        })).collect::<Value>(),
        "dissolves": dissolves.map(|frame| json!({
            "time": number(rounded(times[frame], 4)),
        })).collect::<Value>(),
        "drops": drops.iter().map(|drop| json!({
            "time": number(rounded(drop.seconds, 4)),
            "missing": number(rounded(drop.missing, 4)),
        })).collect::<Value>(),
        "frozen": frozen.iter().map(|part| json!({
            "start": number(part.start),
            "end": number(part.end),
        })).collect::<Value>(),
        "windows": windows,
    })
}

/// Whether a cached value is what this analysis finds.
pub(crate) fn is_study(result: &Value) -> bool {
    let has_numbers = |value: &Value, keys: &[&str]| keys.iter().all(|key| value[key].is_number());
    let are = |key: &str, keys: &[&str]| {
        let list = result[key].as_array();
        list.is_some_and(|list| list.iter().all(|value| has_numbers(value, keys)))
    };
    let measured = [
        "start",
        "end",
        "frames",
        "tracked",
        "brightness",
        "dark",
        "bright",
        "frozen",
    ];
    let maybe_measured = |window: &Value| {
        ["jitter", "motion", "blur"].iter().all(|key| {
            let value = window.get(key);
            value.is_some_and(|value| value.is_null() || value.is_number())
        })
    };
    match result["hasVideo"].as_bool() {
        None => false,
        Some(false) => true,
        Some(true) => {
            has_numbers(result, &["seconds", "frames"])
                && are("drops", &["time", "missing"])
                && are("cuts", &["time", "score"])
                && are("dissolves", &["time"])
                && are("frozen", &["start", "end"])
                && are("windows", &measured)
                && result["windows"]
                    .as_array()
                    .is_some_and(|windows| windows.iter().all(maybe_measured))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_frames_and_the_nearest_frame_are_found() {
        let times = [0.0, 0.1, 0.2, 0.6, 0.7, 0.8];
        let drops = drops_in(&times, 0.16);
        assert_eq!(drops.len(), 1);
        assert_eq!((drops[0].frame, drops[0].seconds), (3, 0.6));
        assert!((drops[0].missing - 0.3).abs() < 1e-9);
        assert_eq!(nearest(&times, 0.41), 3);
        assert_eq!(nearest(&times, 0.39), 2);
        assert_eq!(nearest(&times, 9.0), 5);
        assert_eq!(nearest(&times, -1.0), 0);
    }

    #[test]
    fn a_wide_picture_is_wider_than_its_frames() {
        let shape = |width, height| Some(Shape { width, height });
        assert_eq!(covering_width(None), 128.0);
        assert_eq!(covering_width(shape(1080.0, 1920.0)), 128.0);
        assert_eq!(covering_width(shape(2400.0, 1000.0)), 172.8);
    }
}
