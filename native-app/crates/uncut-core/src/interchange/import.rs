use std::collections::{HashMap, HashSet};

use serde_json::json;
use uncut_compat::json::number;
use uncut_compat::number::to_text;
use uncut_model::{AddTrack, Frame, Id, MediaKind, Op, Project, TrackKind};

use super::read::{TimelineClip, TimelineFile, TimelineSource};
use crate::plan::fields::Fields;

/// Why a timeline doesn't go into a project that has something on its tracks.
pub const NOT_EMPTY: &str =
    "A timeline file goes in an empty project: start a new project and import it there.";

/// The media a clip plays, and as what: a video is heard only where its kind here is a sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaRef {
    pub id: Id,
    pub kind: MediaKind,
}

/// The edit that puts a timeline in a project.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineImport {
    pub ops: Vec<Op>,
    pub warnings: Vec<String>,
}

impl TimelineImport {
    pub fn clips(&self) -> usize {
        let items = self.ops.iter().filter(|op| matches!(op, Op::InsertItem(_)));
        items.count()
    }
}

/// Ids nothing in the project has.
struct Ids<'a> {
    taken: &'a mut HashSet<Id>,
    /// The number to try next for a name that was given before.
    next: HashMap<String, usize>,
}

impl Ids<'_> {
    fn free(&mut self, stem: String) -> Id {
        let next = self.next.entry(stem.clone()).or_insert(1);
        loop {
            let id = match *next {
                1 => stem.clone(),
                number => format!("{stem}-{number}"),
            };
            *next += 1;
            if self.taken.insert(id.clone()) {
                return id;
            }
        }
    }
}

/// Puts a timeline in a project that has nothing on its tracks. `media_of` names the media of a
/// clip: one without is left out. `taken`: ids in use, to which those made here are added.
pub fn import_timeline(
    project: &Project,
    file: &TimelineFile,
    media_of: impl Fn(&TimelineClip) -> Option<MediaRef>,
    taken: &mut HashSet<Id>,
) -> Result<TimelineImport, &'static str> {
    let is_empty = project.tracks.iter().all(|track| track.items.is_empty());
    let main = project.main_track().filter(|_| is_empty).ok_or(NOT_EMPTY)?;
    let mut planner = Planner {
        media_of: &media_of,
        ids: Ids {
            taken,
            next: HashMap::new(),
        },
        planned: TimelineImport {
            ops: Vec::new(),
            warnings: file.warnings.clone(),
        },
    };
    let mut lanes: HashMap<u64, Vec<&TimelineClip>> = HashMap::new();
    for clip in &file.clips {
        lanes.entry(clip.lane.to_bits()).or_default().push(clip);
    }
    let mut on_main = lanes.remove(&0.0_f64.to_bits()).unwrap_or_default();
    on_main.sort_by(|a, b| a.start.total_cmp(&b.start));
    planner.fill_main(&main.id, &on_main);
    let mut lanes: Vec<_> = lanes.into_values().collect();
    lanes.sort_by(|a, b| b[0].lane.total_cmp(&a[0].lane));
    for clips in &lanes {
        planner.add_lane(clips);
    }
    Ok(planner.planned)
}

struct Planner<'a> {
    media_of: &'a dyn Fn(&TimelineClip) -> Option<MediaRef>,
    ids: Ids<'a>,
    planned: TimelineImport,
}

impl Planner<'_> {
    fn fill_main(&mut self, main: &str, clips: &[&TimelineClip]) {
        let mut end: Frame = 0.0;
        for clip in clips {
            let Some(item) = self.item(clip) else {
                continue;
            };
            let gap = (clip.start - end).max(0.0);
            let follows = gap == 0.0 && end > 0.0;
            let dissolve = clip.dissolve.filter(|_| follows);
            let item = item.when(gap > 0.0, |item| item.number("gap", gap)).when(
                dissolve.is_some(),
                |item| {
                    let duration = number(dissolve.unwrap_or_default());
                    let transition =
                        json!({ "module": "transition.crossfade", "duration": duration });
                    item.value("transitionIn", transition)
                },
            );
            self.planned.ops.push(item.insert_on(main));
            end = clip.start + clip.duration;
        }
    }

    fn add_lane(&mut self, clips: &[&TimelineClip]) {
        let lane = clips[0].lane;
        let is_title = |clip: &TimelineClip| matches!(clip.plays, TimelineSource::Title(_));
        let (kind, name) = if lane < 0.0 {
            (TrackKind::Audio, "Audio")
        } else if clips.iter().all(|clip| is_title(clip)) {
            (TrackKind::Text, "Text")
        } else {
            (TrackKind::Video, "Video")
        };
        let lane_number = to_text(lane.abs());
        let id = self.ids.free(format!("t-{kind}-{lane_number}"));
        let track = Fields::new()
            .text("id", &id)
            .text("kind", &kind.to_string())
            .text("name", &format!("{name} {lane_number}"))
            .value("items", json!([]));
        let track = AddTrack {
            index: (lane > 0.0).then_some(0.0),
            ..AddTrack::new(track.into_object())
        };
        self.planned.ops.push(track.into());
        for clip in clips {
            if let Some(item) = self.item(clip) {
                let item = item.number("start", clip.start);
                self.planned.ops.push(item.insert_on(&id));
            }
        }
    }

    fn item(&mut self, clip: &TimelineClip) -> Option<Fields> {
        let name = clip.name.as_deref();
        let kind = match clip.plays {
            TimelineSource::File(_) => "picture",
            TimelineSource::Title(_) => "text",
        };
        let id = self
            .ids
            .free(format!("i-{}", id_part(name.unwrap_or(kind))));
        let item = match &clip.plays {
            TimelineSource::Title(text) => Fields::new()
                .text("id", &id)
                .text("type", "text")
                .number("duration", clip.duration)
                .text("text", text)
                .value("style", json!({ "preset": "text.title" })),
            TimelineSource::File(path) => {
                let Some(media) = (self.media_of)(clip) else {
                    let name = name.unwrap_or(path);
                    self.planned.warnings.push(format!(
                        "{name} is left out: its file couldn't be imported."
                    ));
                    return None;
                };
                let is_sound = media.kind == MediaKind::Audio;
                let gain = clip.gain_db.filter(|gain| *gain != 0.0 && !gain.is_nan());
                Fields::new()
                    .text("id", &id)
                    .text("type", if is_sound { "audio" } else { "clip" })
                    .text("media", &media.id)
                    .number("duration", clip.duration)
                    .when(media.kind != MediaKind::Image, |item| {
                        item.number("in", clip.in_frame)
                    })
                    .when(clip.speed != 1.0, |item| item.number("speed", clip.speed))
                    .when(clip.is_muted && media.kind != MediaKind::Image, |item| {
                        item.flag("mute", true)
                    })
                    .when(gain.is_some(), |item| {
                        item.number("gainDb", gain.unwrap_or_default())
                    })
            }
        };
        Some(item.when(name.is_some(), |item| {
            item.text("name", name.unwrap_or_default())
        }))
    }
}

/// A name in small letters and digits, with dashes for what is between them.
fn id_part(name: &str) -> String {
    let mut part = String::new();
    for letter in name.to_lowercase().chars() {
        if letter.is_ascii_alphanumeric() {
            part.push(letter);
        } else if !part.is_empty() && !part.ends_with('-') {
            part.push('-');
        }
    }
    match part.trim_end_matches('-') {
        "" => "clip".to_owned(),
        part => part.to_owned(),
    }
}
