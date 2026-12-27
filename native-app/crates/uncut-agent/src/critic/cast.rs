//! What the timeline already says about a film, so that nothing has to be measured for it: where its
//! footage cuts, where graphics are on screen, and how much of the frame the footage covers.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use uncut_compat::number::round;
use uncut_core::Timeline;
use uncut_model::{Item, ItemType, MediaKind, Project};

/// A graphic that begins or ends this many frames from a cut cuts there itself.
const BESIDE: i64 = 1;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cast {
    /// The first frames of footage that follows other footage straight.
    pub cuts: Vec<i64>,
    /// When each graphic is on screen.
    pub graphics: Vec<Range<i64>>,
    /// The files of the graphics.
    pub scripts: BTreeSet<String>,
}

impl Cast {
    pub fn of(timeline: &Timeline) -> Self {
        let project = timeline.project();
        let mut cast = Self::default();
        let (mut starts, mut ends) = (BTreeSet::new(), BTreeSet::new());
        for (index, track) in project.tracks.iter().enumerate() {
            if track.hidden == Some(true) {
                continue;
            }
            for (item, start) in track.items.iter().zip(timeline.layout().starts(index)) {
                let frames = round(*start) as i64..round(start + item.duration) as i64;
                if item.item_type == ItemType::Graphic {
                    cast.graphics.push(frames);
                    cast.scripts.extend(item.src.clone());
                } else if is_footage(project, item) {
                    starts.insert(frames.start);
                    ends.insert(frames.end);
                }
            }
        }
        let is_beside = |cut: &i64| {
            let mut edges = cast.graphics.iter().flat_map(|it| [it.start, it.end]);
            edges.any(|edge| (edge - cut).abs() <= BESIDE)
        };
        cast.cuts = starts
            .intersection(&ends)
            .copied()
            .filter(|cut| !is_beside(cut))
            .collect();
        cast
    }

    pub fn has_graphic(&self, frames: &Range<i64>) -> bool {
        let mut graphics = self.graphics.iter();
        graphics.any(|it| it.start < frames.end && frames.start < it.end)
    }

    pub fn cuts_within(&self, frames: Range<i64>) -> bool {
        self.cuts.iter().any(|cut| frames.contains(cut))
    }
}

fn is_footage(project: &Project, item: &Item) -> bool {
    let media = item.media.as_ref();
    let media = media.and_then(|id| project.media.iter().find(|it| it.id == *id));
    item.item_type == ItemType::Clip && media.is_some_and(|it| it.kind != MediaKind::Audio)
}

/// The project with the tracks hidden that hold only videos, which take long to decode.
pub fn without_footage(project: &Project) -> Project {
    let is_video = |item: &Item| {
        let media = item.media.as_ref();
        let media = media.and_then(|id| project.media.iter().find(|it| it.id == *id));
        media.is_some_and(|it| it.kind == MediaKind::Video)
    };
    let mut bare = project.clone();
    for track in &mut bare.tracks {
        if track.items.iter().all(|item| is_video(item)) {
            Arc::make_mut(track).hidden = Some(true);
        }
    }
    bare
}

/// The share of the canvas that the largest footage on screen covers. None without footage.
pub fn footage_share(timeline: &Timeline, frame: i64) -> Option<f64> {
    let project = timeline.project();
    let (width, height) = (project.canvas.width, project.canvas.height);
    let visuals = timeline.visuals_at(frame as f64);
    let footage = visuals.iter().filter(|it| is_footage(project, &it.item));
    let shares = footage.filter_map(|it| {
        let shown = it.clip_box?;
        let (area, content) = (shown.area, shown.content);
        let across = covered([area.x, content.x], [area.w, content.w], width);
        let down = covered([area.y, content.y], [area.h, content.h], height);
        Some(across * down / (width * height))
    });
    shares.max_by(f64::total_cmp)
}

/// What both spans and the canvas have in common.
fn covered(starts: [f64; 2], lengths: [f64; 2], canvas: f64) -> f64 {
    let start = starts[0].max(starts[1]).max(0.0);
    let end = (starts[0] + lengths[0])
        .min(starts[1] + lengths[1])
        .min(canvas);
    (end - start).max(0.0)
}
