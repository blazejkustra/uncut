//! Fits a timeline to the rules of a project before it goes into one. What other editors allow and a
//! project doesn't is changed as little as it can be, and said.

use std::collections::{HashMap, HashSet};

use uncut_compat::number::to_text;
use uncut_model::{Canvas, Frame, Id, MediaKind, Op, Project};

use super::import::{MediaRef, import_timeline};
use super::losses::Warnings;
use super::read::{TimelineClip, TimelineFile, TimelineSource};
use crate::text::name_shipped_fonts;

/// More than a year. A file that says more has its times wrong.
const LAST_FRAME: Frame = 1e9;
/// Part of a frame that a speed's three digits may leave.
const ROUNDING: Frame = 0.01;
const MOST_LANES: usize = 100;
const SIDES: std::ops::RangeInclusive<f64> = 16.0..=8192.0;

/// What is known of a file that a timeline plays.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownMedia {
    pub id: Id,
    pub kind: MediaKind,
    pub has_sound: bool,
    /// How long it is, None when nobody knows.
    pub frames: Option<Frame>,
}

/// The edit that builds a timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct SettledImport {
    /// The size and rate the project gets first.
    pub canvas: Option<Canvas>,
    pub ops: Vec<Op>,
    pub warnings: Vec<String>,
}

/// The canvas of a project that a timeline goes into. The times of the file count at its rate.
pub fn canvas_of(project: &Project, file: &TimelineFile) -> Option<Canvas> {
    let is_side = |side: f64| side.fract() == 0.0 && SIDES.contains(&side);
    let own = file.canvas.as_ref();
    let own = own.filter(|canvas| is_side(canvas.width) && is_side(canvas.height));
    if own.is_some() {
        return own.cloned();
    }
    let kept = Canvas {
        fps: file.fps,
        ..project.canvas.clone()
    };
    (file.fps != project.canvas.fps).then_some(kept)
}

/// Refuses a file with more lanes than a project can show.
pub fn check_lanes(file: &TimelineFile) -> Result<(), String> {
    if lanes_of(&file.clips).len() <= MOST_LANES {
        return Ok(());
    }
    Err(format!(
        "That FCPXML file has more than {MOST_LANES} lanes, which is more than Uncut reads."
    ))
}

/// Each lane once, with the main track among them, from the lowest up.
fn lanes_of(clips: &[TimelineClip]) -> Vec<f64> {
    let mut lanes: Vec<f64> = clips.iter().map(|clip| clip.lane).chain([0.0]).collect();
    lanes.sort_by(f64::total_cmp);
    lanes.dedup();
    lanes
}

/// `import_timeline` for media that is known by the paths in the file.
pub fn settle_import(
    project: &Project,
    file: &TimelineFile,
    media: &HashMap<String, KnownMedia>,
    taken: &mut HashSet<Id>,
) -> Result<SettledImport, &'static str> {
    let mut settler = Settler {
        media,
        clips: Vec::new(),
        warnings: file.warnings.iter().cloned().collect(),
    };
    let canvas = canvas_of(project, file);
    settler.warn_of_size(file, canvas.as_ref());
    settler.take(&file.clips);
    settler.part_lanes();
    settler.settle_dissolves();
    settler.settle_overlaps();
    settler.number_lanes();
    let settled = TimelineFile {
        clips: settler.clips,
        warnings: settler.warnings.into_iter().collect(),
        ..file.clone()
    };
    let media_of = |clip: &TimelineClip| {
        let known = known_media(media, clip)?;
        let is_heard_only = clip.lane < 0.0;
        Some(MediaRef {
            id: known.id.clone(),
            kind: if is_heard_only {
                MediaKind::Audio
            } else {
                known.kind
            },
        })
    };
    let mut planned = import_timeline(project, &settled, media_of, taken)?;
    name_shipped_fonts(project, &mut planned.ops);
    Ok(SettledImport {
        canvas,
        ops: planned.ops,
        warnings: planned.warnings,
    })
}

fn known_media<'a>(
    media: &'a HashMap<String, KnownMedia>,
    clip: &TimelineClip,
) -> Option<&'a KnownMedia> {
    match &clip.plays {
        TimelineSource::File(path) => media.get(path),
        TimelineSource::Title(_) => None,
    }
}

fn name_of(clip: &TimelineClip) -> &str {
    match (&clip.name, &clip.plays) {
        (Some(name), _) => name,
        (None, TimelineSource::File(path)) => path,
        (None, TimelineSource::Title(_)) => "A title",
    }
}

struct Settler<'a> {
    media: &'a HashMap<String, KnownMedia>,
    clips: Vec<TimelineClip>,
    warnings: Warnings,
}

impl Settler<'_> {
    fn leave_out(&mut self, clip: &TimelineClip, why: &str) {
        let name = name_of(clip);
        self.warnings.insert(format!("{name} is left out: {why}"));
    }

    fn warn_of_size(&mut self, file: &TimelineFile, taken: Option<&Canvas>) {
        let Some(own) = &file.canvas else { return };
        let is_taken = taken.is_some_and(|it| (it.width, it.height) == (own.width, own.height));
        if !is_taken {
            let (width, height) = (to_text(own.width), to_text(own.height));
            self.warnings.insert(format!(
                "A project can't be {width} × {height}, so it keeps its own size."
            ));
        }
    }

    fn take(&mut self, clips: &[TimelineClip]) {
        for clip in clips {
            let times = [clip.start, clip.in_frame, clip.duration];
            if times.iter().any(|time| time.abs() > LAST_FRAME) {
                self.leave_out(clip, "its times can't be right.");
                continue;
            }
            let mut clip = clip.clone();
            if clip.start < 0.0 {
                clip.in_frame -= clip.start * clip.speed;
                clip.duration += clip.start;
                clip.start = 0.0;
            }
            if clip.duration <= 0.0 {
                continue;
            }
            let known = known_media(self.media, &clip);
            let can_be_heard = known.is_some_and(|media| media.has_sound);
            let is_missing = known.is_none() && matches!(clip.plays, TimelineSource::File(_));
            if clip.lane < 0.0 && !can_be_heard && !is_missing {
                self.leave_out(&clip, "under the main track it wouldn't show.");
                continue;
            }
            let length = known.and_then(|media| media.frames);
            if let Some(length) = length
                && !self.keep_in_file(&mut clip, length)
            {
                self.leave_out(&clip, "its file ends before the part it plays.");
                continue;
            }
            self.clips.push(clip);
        }
    }

    /// False when nothing of the file is left to play.
    fn keep_in_file(&mut self, clip: &mut TimelineClip, length: Frame) -> bool {
        let past = (clip.in_frame + clip.duration * clip.speed - length) / clip.speed;
        let past = (past - ROUNDING).ceil();
        let is_rounded = past == 1.0 && clip.in_frame >= 1.0;
        if past <= 0.0 {
            return true;
        }
        if is_rounded {
            clip.in_frame -= 1.0;
            return true;
        }
        clip.duration -= past;
        if clip.duration > 0.0 {
            let name = name_of(clip);
            let frames = to_text(past);
            let plural = if past == 1.0 { "" } else { "s" };
            self.warnings.insert(format!(
                "{name} is {frames} frame{plural} shorter: its file ends there."
            ));
        }
        clip.duration > 0.0
    }

    /// Sounds and titles get lanes of their own, as the tracks of a project have one kind each.
    fn part_lanes(&mut self) {
        let mut lowest = self.clips.iter().map(|clip| clip.lane).fold(0.0, f64::min);
        let mut sound_lanes: HashMap<u64, f64> = HashMap::new();
        let on_pictures = self.clips.iter().filter(|clip| {
            let kind = known_media(self.media, clip).map(|media| media.kind);
            let is_title = matches!(clip.plays, TimelineSource::Title(_));
            !is_title && kind != Some(MediaKind::Audio)
        });
        let picture_lanes: HashSet<u64> = on_pictures.map(|clip| clip.lane.to_bits()).collect();
        for clip in &mut self.clips {
            let kind = known_media(self.media, clip).map(|media| media.kind);
            if clip.lane >= 0.0 && kind == Some(MediaKind::Audio) {
                let lane = sound_lanes.entry(clip.lane.to_bits()).or_insert_with(|| {
                    lowest -= 1.0;
                    lowest
                });
                clip.lane = *lane;
                clip.dissolve = None;
            } else if clip.lane > 0.0
                && matches!(clip.plays, TimelineSource::Title(_))
                && picture_lanes.contains(&clip.lane.to_bits())
            {
                clip.lane += 0.5;
            }
        }
    }

    /// Both clips of a dissolve play past the cut, so their files need frames there.
    fn settle_dissolves(&mut self) {
        let mut on_main: Vec<usize> = (0..self.clips.len())
            .filter(|index| self.clips[*index].lane == 0.0)
            .filter(|index| {
                let clip = &self.clips[*index];
                let is_title = matches!(clip.plays, TimelineSource::Title(_));
                is_title || known_media(self.media, clip).is_some()
            })
            .collect();
        on_main.sort_by(|a, b| self.clips[*a].start.total_cmp(&self.clips[*b].start));
        for pair in on_main.windows(2) {
            let (before, clip) = (&self.clips[pair[0]], &self.clips[pair[1]]);
            let Some(asked) = clip.dissolve else { continue };
            if clip.start > before.start + before.duration {
                continue;
            }
            let most = self.longest_dissolve(before, clip);
            if asked >= 1.0 && asked <= most {
                continue;
            }
            let name = name_of(clip);
            let is_kept = asked >= 1.0 && most >= 2.0;
            self.warnings.insert(if is_kept {
                format!("The dissolve into {name} is shorter: its clips have no more to show.")
            } else {
                format!("The dissolve into {name} is a cut: its clips have no more to show.")
            });
            self.clips[pair[1]].dissolve = is_kept.then_some(most);
        }
    }

    fn longest_dissolve(&self, before: &TimelineClip, clip: &TimelineClip) -> Frame {
        let video_of = |clip| {
            let media = known_media(self.media, clip);
            media.filter(|media| media.kind == MediaKind::Video)
        };
        let half = (before.duration.min(clip.duration) / 2.0).floor();
        let ahead = video_of(clip).map_or(f64::INFINITY, |_| clip.in_frame / clip.speed);
        let behind = video_of(before).and_then(|media| media.frames);
        let behind = behind.map_or(f64::INFINITY, |frames| {
            (frames - before.in_frame) / before.speed - before.duration
        });
        half.min(2.0 * ahead).min(2.0 * behind).floor()
    }

    /// Times rounded to frames may put two clips of a lane one frame over each other.
    fn settle_overlaps(&mut self) {
        let clips = std::mem::take(&mut self.clips);
        let (mut free, on_main): (Vec<_>, Vec<_>) =
            clips.into_iter().partition(|clip| clip.lane != 0.0);
        free.sort_by(|a, b| {
            let by_lane = b.lane.total_cmp(&a.lane);
            by_lane.then(a.start.total_cmp(&b.start))
        });
        self.clips = on_main;
        for clip in free {
            if let Some(before) = self.clips.last_mut().filter(|it| it.lane == clip.lane) {
                let over = before.start + before.duration - clip.start;
                if over > 0.0 && before.duration > over && over <= 1.0 {
                    before.duration -= over;
                } else if over > 0.0 {
                    self.leave_out(&clip, "another clip of its lane plays there.");
                    continue;
                }
            }
            self.clips.push(clip);
        }
    }

    fn number_lanes(&mut self) {
        let lanes = lanes_of(&self.clips);
        let is_fine = |lane: &f64| lane.fract() == 0.0 && lane.abs() <= MOST_LANES as f64;
        if lanes.iter().all(is_fine) {
            return;
        }
        let main = lanes.iter().position(|lane| *lane == 0.0).unwrap_or(0) as f64;
        for clip in &mut self.clips {
            let index = lanes.partition_point(|lane| *lane < clip.lane);
            clip.lane = index as f64 - main;
        }
    }
}
