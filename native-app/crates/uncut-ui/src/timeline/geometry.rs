//! Where things are on the timeline: frames across, lanes down. Points of the lanes' area, whose
//! left edge is the end of the track heads.

use super::board::{Board, LaneKind};

/// Space above and below a clip in its lane.
pub const INSET: f32 = 3.0;
/// The strip with a clip's name.
pub const NAME_STRIP: f32 = 17.0;
/// A clip narrower than this shows only its colour.
pub const BARE_BELOW: f32 = 24.0;
/// A clip lower than this has no pictures.
pub const FLAT_BELOW: f32 = 40.0;
pub const LANE_HEIGHTS: (f32, f32) = (28.0, 240.0);
/// Points per frame at the closest zoom.
pub const CLOSEST: f64 = 24.0;
/// The whole project fills this part of the width at the widest zoom.
const WIDEST_FILL: f64 = 0.6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LaneSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl LaneSize {
    pub const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    pub fn name(self) -> &'static str {
        match self {
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
        }
    }

    pub fn height(self, kind: LaneKind) -> f32 {
        let of = |small, medium, large| match self {
            Self::Small => small,
            Self::Medium => medium,
            Self::Large => large,
        };
        match kind {
            LaneKind::Picture => of(32.0, 40.0, 64.0),
            LaneKind::Main => of(40.0, 52.0, 80.0),
            LaneKind::Sound => of(40.0, 64.0, 112.0),
            LaneKind::Text => of(30.0, 30.0, 40.0),
        }
    }
}

/// The lanes' tops and heights, top lane first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    rows: Vec<(f32, f32)>,
}

impl Rows {
    pub fn new(heights: impl IntoIterator<Item = f32>) -> Self {
        let mut top = 0.0;
        let row = |height: f32| {
            let row = (top, height);
            top += height;
            row
        };
        Self {
            rows: heights.into_iter().map(row).collect(),
        }
    }

    pub fn get(&self, lane: usize) -> (f32, f32) {
        self.rows.get(lane).copied().unwrap_or((self.total(), 0.0))
    }

    pub fn total(&self) -> f32 {
        self.rows.last().map_or(0.0, |(top, height)| top + height)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn at(&self, y: f32) -> Option<usize> {
        let row = self.rows.partition_point(|(top, height)| top + height <= y);
        (y >= 0.0 && row < self.rows.len()).then_some(row)
    }

    /// The lane whose lower edge is near.
    pub fn edge_at(&self, y: f32, reach: f32) -> Option<usize> {
        self.rows
            .iter()
            .position(|(top, height)| (top + height - y).abs() <= reach)
    }
}

/// How frames lie across the lanes' area.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    /// Points per frame.
    pub per_frame: f64,
    /// Points scrolled away at the left.
    pub scroll: f64,
}

impl Scale {
    pub fn x(&self, frame: f64) -> f32 {
        (frame * self.per_frame - self.scroll) as f32
    }

    pub fn frame(&self, x: f32) -> f64 {
        ((f64::from(x) + self.scroll) / self.per_frame).max(0.0)
    }

    pub fn frames(&self, points: f32) -> f64 {
        f64::from(points) / self.per_frame
    }

    /// Another zoom with the same frame under the same point.
    pub fn zoomed(&self, per_frame: f64, x: f32) -> Self {
        let frame = (f64::from(x) + self.scroll) / self.per_frame;
        Self {
            per_frame,
            scroll: (frame * per_frame - f64::from(x)).max(0.0),
        }
    }
}

/// A project without items shows this many frames.
const EMPTY: f64 = 300.0;

/// What the zoom may be for a project that long in a width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomRange {
    pub widest: f64,
    pub fit: f64,
}

impl ZoomRange {
    pub fn new(end: f64, width: f32) -> Self {
        let length = match end < 1.0 {
            true => EMPTY,
            false => end,
        };
        let whole = f64::from(width.max(1.0)) / length;
        Self {
            widest: (whole * WIDEST_FILL).min(CLOSEST),
            fit: (whole * 0.98).min(CLOSEST),
        }
    }

    pub fn clamp(&self, per_frame: f64) -> f64 {
        per_frame.clamp(self.widest, CLOSEST)
    }

    /// The place on a slider from 0 to 1. Every step multiplies the zoom by the same.
    pub fn slider(&self, per_frame: f64) -> f64 {
        let whole = (CLOSEST / self.widest).ln();
        if whole <= 0.0 {
            return 0.0;
        }
        ((self.clamp(per_frame) / self.widest).ln() / whole).clamp(0.0, 1.0)
    }

    pub fn at_slider(&self, value: f64) -> f64 {
        self.widest * (CLOSEST / self.widest).powf(value.clamp(0.0, 1.0))
    }
}

/// How far the lanes can be scrolled across: half a width past the end.
pub fn scroll_limit(end: f64, per_frame: f64, width: f32) -> f64 {
    (end * per_frame - f64::from(width) / 2.0).max(0.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Box {
    pub fn between(a: (f32, f32), b: (f32, f32)) -> Self {
        Self {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: (a.0 - b.0).abs(),
            h: (a.1 - b.1).abs(),
        }
    }

    pub fn touches(&self, other: &Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

/// A clip's box. One point stays free at its right for the gap between neighbours.
pub fn clip_box(row: (f32, f32), scale: &Scale, start: f64, duration: f64) -> Box {
    let x = scale.x(start);
    let end = scale.x(start + duration);
    Box {
        x: x + 0.5,
        y: row.0 + INSET,
        w: (end - x - 1.0).max(1.0),
        h: (row.1 - 2.0 * INSET).max(1.0),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Start,
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Clip {
        lane: usize,
        clip: usize,
    },
    Trim {
        lane: usize,
        clip: usize,
        edge: Edge,
    },
    Empty {
        lane: Option<usize>,
    },
}

/// How far a trim handle reaches into a clip and out of it.
const GRAB: (f32, f32) = (8.0, 4.0);

/// What lies under a point. Between two touching clips the nearer edge wins, and a clip keeps at
/// least a third of its width for moving it.
pub fn target_at(board: &Board, rows: &Rows, scale: &Scale, x: f32, y: f32) -> Target {
    let Some(lane) = rows.at(y) else {
        return Target::Empty { lane: None };
    };
    let clips = &board.lanes[lane].clips;
    let (from, to) = (scale.frame(x - GRAB.1), scale.frame(x + GRAB.1));
    let first = clips.partition_point(|clip| clip.end() < from);
    let last = clips.partition_point(|clip| clip.start <= to);
    let near = (first..last.max(first)).map(|clip| {
        let there = clip_box(
            rows.get(lane),
            scale,
            clips[clip].start,
            clips[clip].duration,
        );
        (clip, there)
    });
    let near: Vec<(usize, Box)> = near.collect();
    let edges = near.iter().flat_map(|(clip, there)| {
        let reach = GRAB.0.min(there.w / 3.0);
        [
            (*clip, Edge::Start, x - there.x, reach),
            (*clip, Edge::End, there.x + there.w - x, reach),
        ]
    });
    let edge = edges
        .filter(|(_, _, inside, reach)| -GRAB.1 <= *inside && inside <= reach)
        .min_by(|a, b| a.2.abs().total_cmp(&b.2.abs()));
    if let Some((clip, edge, ..)) = edge {
        return Target::Trim { lane, clip, edge };
    }
    let inside = near
        .iter()
        .find(|(_, there)| there.x <= x && x < there.x + there.w);
    match inside {
        Some((clip, _)) => Target::Clip { lane, clip: *clip },
        None => Target::Empty { lane: Some(lane) },
    }
}

/// The ruler's marks: labels at least 64 points apart, and what a label counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marks {
    /// Frames from label to label.
    pub label: f64,
    /// Smaller marks from one label to the next.
    pub parts: u32,
    pub in_frames: bool,
}

const LABEL_APART: f64 = 64.0;

impl Marks {
    pub fn new(per_frame: f64, fps: f64) -> Self {
        let wide = |frames: f64| frames * per_frame >= LABEL_APART;
        let whole = fps.round();
        let small = [1.0, 2.0, 5.0, 10.0, 15.0]
            .into_iter()
            .find(|frames| *frames < whole && wide(*frames));
        if let Some(label) = small {
            return Self {
                label,
                parts: if label >= 10.0 { 5 } else { label as u32 },
                in_frames: true,
            };
        }
        let steps = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0];
        let steps = [1.0, 60.0, 3600.0]
            .into_iter()
            .flat_map(|unit| steps.map(|step| step * unit));
        let mut steps = steps.map(|seconds| (seconds, seconds * fps));
        let (seconds, label) = steps
            .find(|(_, frames)| wide(*frames))
            .unwrap_or((108_000.0, 108_000.0 * fps));
        Self {
            label,
            parts: if (seconds / 5.0) % 1.0 == 0.0 { 5 } else { 2 },
            in_frames: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::board::tests::sample;
    use super::*;

    const SCALE: Scale = Scale {
        per_frame: 2.0,
        scroll: 100.0,
    };

    fn rows() -> Rows {
        let board = sample();
        Rows::new(
            board
                .lanes
                .iter()
                .map(|lane| LaneSize::Medium.height(lane.kind)),
        )
    }

    #[test]
    fn frames_and_points_go_both_ways() {
        assert_eq!(SCALE.x(100.0), 100.0);
        assert_eq!(SCALE.frame(100.0), 100.0);
        assert_eq!(SCALE.frame(-500.0), 0.0);
    }

    #[test]
    fn zooming_keeps_the_frame_under_the_pointer() {
        let closer = SCALE.zoomed(6.0, 300.0);
        assert_eq!(closer.frame(300.0), SCALE.frame(300.0));
        let at_start = SCALE.zoomed(0.1, 300.0);
        assert_eq!(at_start.scroll, 0.0);
    }

    #[test]
    fn the_slider_covers_the_whole_range() {
        let range = ZoomRange::new(1000.0, 1000.0);
        assert_eq!(range.widest, 0.6);
        assert!((range.slider(range.widest)).abs() < 1e-9);
        assert!((range.slider(CLOSEST) - 1.0).abs() < 1e-9);
        let middle = range.at_slider(0.5);
        assert!((range.slider(middle) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn a_very_short_project_still_has_a_zoom() {
        let range = ZoomRange::new(2.0, 1000.0);
        assert_eq!((range.widest, range.fit), (CLOSEST, CLOSEST));
        assert_eq!(range.slider(CLOSEST), 0.0);
    }

    #[test]
    fn a_point_finds_its_lane() {
        let rows = rows();
        assert_eq!(rows.total(), 30.0 + 52.0 + 64.0 + 64.0);
        assert_eq!(rows.at(0.0), Some(0));
        assert_eq!(rows.at(30.0), Some(1));
        assert_eq!(rows.at(81.9), Some(1));
        assert_eq!(rows.at(500.0), None);
        assert_eq!(rows.at(-1.0), None);
        assert_eq!(rows.edge_at(84.0, 3.0), Some(1));
    }

    #[test]
    fn edges_are_grabbed_from_both_sides_and_the_middle_moves() {
        let (board, rows) = (sample(), rows());
        let at = |x| target_at(&board, &rows, &SCALE, x, 50.0);
        let trim = |clip, edge| Target::Trim {
            lane: 1,
            clip,
            edge,
        };
        assert_eq!(at(140.0), trim(1, Edge::Start));
        assert_eq!(at(137.0), trim(1, Edge::Start));
        assert_eq!(at(147.0), trim(1, Edge::Start));
        assert_eq!(at(200.0), Target::Clip { lane: 1, clip: 1 });
        assert_eq!(at(120.0), Target::Empty { lane: Some(1) });
    }

    #[test]
    fn between_touching_clips_the_nearer_edge_wins() {
        let (board, rows) = (sample(), rows());
        let at = |x| target_at(&board, &rows, &SCALE, x, 50.0);
        let trim = |clip, edge| Target::Trim {
            lane: 1,
            clip,
            edge,
        };
        assert_eq!(at(258.0), trim(1, Edge::End));
        assert_eq!(at(262.0), trim(2, Edge::Start));
    }

    #[test]
    fn labels_keep_their_distance_at_every_zoom() {
        for fps in [23.976, 25.0, 29.97, 30.0, 60.0] {
            for step in 0..60 {
                let per_frame = 0.0005 * 1.2_f64.powi(step);
                let marks = Marks::new(per_frame, fps);
                assert!(marks.label * per_frame >= LABEL_APART, "{per_frame} {fps}");
            }
        }
        let close = Marks::new(24.0, 30.0);
        assert_eq!((close.label, close.in_frames), (5.0, true));
        let mock = Marks::new(1238.0 / 630.0, 30.0);
        assert_eq!((mock.label, mock.parts, mock.in_frames), (60.0, 2, false));
    }

    #[test]
    fn a_marquee_touches_what_it_covers() {
        let marquee = Box::between((50.0, 40.0), (10.0, 10.0));
        let there = |x| Box {
            x,
            y: 0.0,
            w: 10.0,
            h: 20.0,
        };
        assert!(marquee.touches(&there(45.0)));
        assert!(!marquee.touches(&there(50.0)));
    }
}
