//! How the timeline is looked at: zoom, scroll, tool, lane heights. None of it is in the project.

use std::collections::HashMap;

use gpui::{Context, Entity};
use uncut_model::Id;

use crate::preferences::{LaneHeights, on_preferences, prefer, preferences};
use crate::timeline::board::{Board, LaneKind};
use crate::timeline::curves::Curve;
use crate::timeline::geometry::{
    LANE_HEIGHTS, LaneRoom, LaneSize, Rows, Scale, ZoomRange, is_empty, scroll_limit,
};
use crate::tool_keys::ToolKeys;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Select,
    Blade,
    Slip,
    Roll,
    Hand,
}

/// The key that ⌫ removes.
#[derive(Clone, Debug, PartialEq)]
pub struct PickedKey {
    pub item: Id,
    pub curve: Curve,
    /// From the item's start.
    pub frame: f64,
}

#[derive(Clone, PartialEq)]
pub struct Stage {
    pub tool: Tool,
    pub(crate) keys: ToolKeys,
    pub snapping: bool,
    pub linking: bool,
    pub lane_size: LaneSize,
    heights: HashMap<Id, f32>,
    /// The folder of the open project, for what is kept of each.
    project: Option<String>,
    /// The lanes of keys that are open under each track.
    curves: HashMap<Id, Vec<Curve>>,
    /// What the rows of elements take under each track.
    element_rooms: HashMap<Id, f32>,
    pub picked: Option<PickedKey>,
    /// A clip, and which of its zooms.
    pub picked_zoom: Option<(Id, usize)>,
    /// Points per frame. `None` fits the project.
    zoom: Option<f64>,
    scroll: f64,
    pub scroll_y: f32,
    /// The size of the lanes' area.
    pub width: f32,
    pub height: f32,
    /// Where it is in the window.
    pub corner: (f32, f32),
    end: f64,
    pub mark_in: Option<f64>,
    pub mark_out: Option<f64>,
    /// The Mixer has the place of the lanes.
    pub shows_mixer: bool,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            tool: Tool::Select,
            keys: ToolKeys::default(),
            snapping: true,
            linking: true,
            lane_size: LaneSize::Medium,
            heights: HashMap::new(),
            project: None,
            curves: HashMap::new(),
            element_rooms: HashMap::new(),
            picked: None,
            picked_zoom: None,
            zoom: None,
            scroll: 0.0,
            scroll_y: 0.0,
            width: 0.0,
            height: 0.0,
            corner: (0.0, 0.0),
            end: 0.0,
            mark_in: None,
            mark_out: None,
            shows_mixer: false,
        }
    }
}

/// Redraws the view when the timeline changes in any way but its place across.
pub fn redraw_unless_scrolled<V: 'static>(stage: &Entity<Stage>, cx: &mut Context<V>) {
    let mut seen = stage.read(cx).clone();
    cx.observe(stage, move |_, stage, cx| {
        let now = Stage {
            scroll: seen.scroll,
            ..stage.read(cx).clone()
        };
        if now != seen {
            seen = now;
            cx.notify();
        }
    })
    .detach();
}

const KEY_ZOOM: f64 = 1.5;
/// The view pages once the playhead passes this part of the width.
const PAGE_AT: f64 = 0.9;
/// Points of an item that say where it is.
const LEAST_SHOWN: f32 = 80.0;

impl Stage {
    pub fn new(cx: &mut Context<Self>) -> Self {
        on_preferences(cx, |this, cx| {
            let snapping = preferences(cx).snapping;
            if this.snapping != snapping {
                this.snapping = snapping;
                cx.notify();
            }
        });
        Self {
            snapping: preferences(cx).snapping,
            ..Self::default()
        }
    }

    /// Another timeline of the project is shown whole.
    pub fn show_other(&mut self, end: f64, cx: &mut Context<Self>) {
        self.curves.clear();
        (self.picked, self.picked_zoom) = (None, None);
        (self.mark_in, self.mark_out) = (None, None);
        (self.zoom, self.scroll, self.scroll_y) = (None, 0.0, 0.0);
        self.end = end;
        cx.notify();
    }

    /// Forgets what belonged to the project before.
    pub fn switch(&mut self, project: Option<String>, end: f64, cx: &mut Context<Self>) {
        let mut kept = preferences(cx).lane_heights.iter();
        let kept = kept.find(|it| Some(&it.project) == project.as_ref());
        let kept = kept.cloned().unwrap_or_default();
        *self = Self {
            tool: self.tool,
            keys: self.keys.clone(),
            snapping: self.snapping,
            linking: self.linking,
            lane_size: kept.size,
            heights: kept.own,
            project,
            width: self.width,
            height: self.height,
            end,
            shows_mixer: self.shows_mixer,
            ..Self::default()
        };
        cx.notify();
    }

    pub fn set_end(&mut self, end: f64, cx: &mut Context<Self>) {
        if self.end != end {
            if self.zoom.is_none() && !is_empty(self.end) {
                self.zoom = Some(self.scale().per_frame);
            }
            self.end = end;
            cx.notify();
        }
    }

    pub fn set_corner(&mut self, corner: (f32, f32)) {
        self.corner = corner;
    }

    /// While the window draws, when nobody hears of a change: they are told right after.
    pub fn set_size(&mut self, width: f32, height: f32, cx: &mut Context<Self>) {
        if (self.width, self.height) != (width, height) {
            (self.width, self.height) = (width, height);
            let stage = cx.entity();
            cx.defer(move |cx| stage.update(cx, |_, cx| cx.notify()));
        }
    }

    pub fn range(&self) -> ZoomRange {
        ZoomRange::new(self.end, self.width)
    }

    pub fn scale(&self) -> Scale {
        let range = self.range();
        let per_frame = range.clamp(self.zoom.unwrap_or(range.fit));
        let limit = scroll_limit(self.end, per_frame, self.width);
        Scale {
            per_frame,
            scroll: self.scroll.clamp(0.0, limit),
        }
    }

    pub fn rows(&self, board: &Board) -> Rows {
        Rows::with_room(board.lanes.iter().map(|lane| LaneRoom {
            height: self.lane_height(lane.id(), lane.kind),
            elements: self.element_rooms.get(lane.id()).copied().unwrap_or(0.0),
            curves: self.curves(lane.id()).to_vec(),
        }))
    }

    pub fn set_element_rooms(&mut self, rooms: HashMap<Id, f32>, cx: &mut Context<Self>) {
        if self.element_rooms != rooms {
            self.element_rooms = rooms;
            cx.notify();
        }
    }

    pub fn curves(&self, track: &str) -> &[Curve] {
        self.curves.get(track).map_or(&[], Vec::as_slice)
    }

    pub fn has_curves(&self) -> bool {
        !self.curves.is_empty()
    }

    pub fn show_curve(&mut self, track: &str, curve: Curve, shows: bool, cx: &mut Context<Self>) {
        let mut open = self.curves.remove(track).unwrap_or_default();
        open.retain(|it| *it != curve);
        if shows {
            open.push(curve);
        }
        if !open.is_empty() {
            self.curves.insert(track.to_string(), open);
        }
        cx.notify();
    }

    /// Scrolls until a track with its open lanes shows down to the last one.
    pub fn reveal_curves(&mut self, board: &Board, track: &str) {
        let Some(lane) = board.lanes.iter().position(|lane| lane.id() == track) else {
            return;
        };
        let rows = self.rows(board);
        let top = rows.get(lane).0;
        let bottom = rows.curve_row(lane, self.curves(track).len()).0;
        let deepest = top.max(0.0);
        self.scroll_y = self.scroll_y.max((bottom - self.height).min(deepest));
    }

    /// Brings an item into view when hardly anything of it shows.
    pub fn show_item(&mut self, board: &Board, id: &str, cx: &mut Context<Self>) {
        let Some(at) = board.find(id) else { return };
        let clip = board.at(at);
        let scale = self.scale();
        let (from, to) = (scale.x(clip.start), scale.x(clip.end()));
        let shown = to.min(self.width) - from.max(0.0);
        if shown < (to - from).min(LEAST_SHOWN) {
            let room = self.width - (to - from);
            let left = (room / 2.0).max(self.width * 0.1);
            self.scroll = scale.scroll + f64::from(from - left);
        }
        let (top, height) = self.rows(board).get(at.lane);
        let lowest = (top + height - self.height).min(top);
        self.scroll_y = self.scroll_y.clamp(lowest.max(0.0), top);
        cx.notify();
    }

    pub fn pick_key(&mut self, picked: Option<PickedKey>, cx: &mut Context<Self>) {
        if self.picked != picked || self.picked_zoom.is_some() {
            (self.picked, self.picked_zoom) = (picked, None);
            cx.notify();
        }
    }

    pub fn pick_zoom(&mut self, zoom: Option<(Id, usize)>, cx: &mut Context<Self>) {
        (self.picked, self.picked_zoom) = (None, zoom);
        cx.notify();
    }

    fn lane_height(&self, id: &str, kind: LaneKind) -> f32 {
        let own = self.heights.get(id).copied();
        own.unwrap_or_else(|| self.lane_size.height(kind))
    }

    pub fn set_lane_height(&mut self, id: &str, height: Option<f32>, cx: &mut Context<Self>) {
        match height {
            Some(height) => {
                let height = height.clamp(LANE_HEIGHTS.0, LANE_HEIGHTS.1);
                self.heights.insert(id.to_string(), height);
            }
            None => {
                self.heights.remove(id);
            }
        }
        cx.notify();
    }

    pub fn grow_lane(&mut self, id: &str, kind: LaneKind, by: f32, cx: &mut Context<Self>) {
        let height = self.lane_height(id, kind) + by;
        self.set_lane_height(id, Some(height), cx);
        self.keep_heights(cx);
    }

    pub fn keep_heights(&self, cx: &mut Context<Self>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        let heights = LaneHeights {
            project,
            size: self.lane_size,
            own: self.heights.clone(),
        };
        prefer(cx, |it| it.keep_lane_heights(heights));
    }

    pub fn set_lane_size(&mut self, size: LaneSize, cx: &mut Context<Self>) {
        self.lane_size = size;
        self.heights.clear();
        self.keep_heights(cx);
        cx.notify();
    }

    pub fn fit(&mut self, cx: &mut Context<Self>) {
        self.zoom = None;
        self.scroll = 0.0;
        cx.notify();
    }

    /// Another zoom with the frame under `x` staying where it is.
    pub fn zoom_to(&mut self, per_frame: f64, x: f32, cx: &mut Context<Self>) {
        let scale = self.scale().zoomed(self.range().clamp(per_frame), x);
        self.zoom = Some(scale.per_frame);
        self.scroll = scale.scroll;
        self.scroll = self.scale().scroll;
        cx.notify();
    }

    /// Zooms around the playhead when it shows, else around the middle.
    pub fn zoom_by_key(&mut self, closer: bool, playhead: f64, cx: &mut Context<Self>) {
        let scale = self.scale();
        let factor = if closer { KEY_ZOOM } else { 1.0 / KEY_ZOOM };
        self.zoom_to(scale.per_frame * factor, self.anchor(playhead), cx);
    }

    pub fn anchor(&self, playhead: f64) -> f32 {
        let x = self.scale().x(playhead);
        match (0.0..=self.width).contains(&x) {
            true => x,
            false => self.width / 2.0,
        }
    }

    pub fn scroll_by(&mut self, across: f64, down: f32, lanes: f32, cx: &mut Context<Self>) {
        let before = (self.scale().scroll, self.scroll_y);
        self.scroll = before.0 + across;
        self.scroll = self.scale().scroll;
        let deepest = (lanes - self.height).max(0.0);
        self.scroll_y = (self.scroll_y + down).clamp(0.0, deepest);
        if before != (self.scroll, self.scroll_y) {
            cx.notify();
        }
    }

    pub fn scroll_to(&mut self, scroll: f64, cx: &mut Context<Self>) {
        self.scroll = scroll;
        self.scroll = self.scale().scroll;
        cx.notify();
    }

    /// Keeps the lanes within reach after they or the panel changed.
    pub fn settle(&mut self, lanes: f32) {
        let deepest = (lanes - self.height).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, deepest);
    }

    /// Turns the page while playing.
    pub fn follow(&mut self, frame: f64, cx: &mut Context<Self>) {
        let scale = self.scale();
        let x = f64::from(scale.x(frame));
        let width = f64::from(self.width);
        if x > width * PAGE_AT || x < 0.0 {
            let target = frame * scale.per_frame - width * 0.1;
            let before = scale.scroll;
            self.scroll = target;
            self.scroll = self.scale().scroll;
            if (self.scroll - before).abs() > 1.0 {
                cx.notify();
            }
        }
    }

    /// Brings a frame into view after a jump.
    pub fn reveal(&mut self, frame: f64, cx: &mut Context<Self>) {
        let scale = self.scale();
        let x = scale.x(frame);
        if !(0.0..=self.width).contains(&x) {
            self.scroll_to(frame * scale.per_frame - f64::from(self.width) / 2.0, cx);
        }
    }

    pub fn set_marks(&mut self, from: Option<f64>, to: Option<f64>, cx: &mut Context<Self>) {
        (self.mark_in, self.mark_out) = match (from, to) {
            (Some(from), Some(to)) if from > to => (Some(to), Some(from)),
            marks => marks,
        };
        cx.notify();
    }

    pub fn pick_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.tool = tool;
        cx.notify();
    }
}
