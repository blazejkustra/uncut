//! The clips of the lanes, painted straight into the window.

mod cards;
mod signs;
mod sound;
mod source;

use std::collections::HashSet;
use std::sync::Arc;

use gpui::{
    App, Background, BorderStyle, Bounds, ContentMask, Corners, Entity, FontWeight, Hsla,
    PathBuilder, Pixels, Point, Rgba, ShapedLine, SharedString, TextAlign, TextRun, Window, fill,
    font, outline, pattern_slash, point, px, size,
};
use uncut_core::plan::BeatMap;
use uncut_model::{Id, Media, MediaKind};

pub use self::cards::{Blocks, block_at, blocks, captions_of};
pub use self::signs::signs_of;
use self::source::Source;
use super::board::{Board, Clip, ClipKind, Lane, LaneKind};
use super::geometry::{BARE_BELOW, FLAT_BELOW, NAME_STRIP, Rows, Scale, clip_box};
use super::heard::Curves;
use super::loudness::{decibels_at, gain_at, level_of};
use crate::host::Peaks;
use crate::parts::figures;
use crate::pictures::Pictures;
use crate::theme;

const RADIUS: Pixels = theme::RADIUS_CLIP;
/// Lines of the volume show from this height.
const LINE_FROM: f32 = 40.0;
/// A clip narrower than this has no picture either.
const SLIVER: f32 = 6.0;
const PICTURE_HEIGHTS: [u32; 4] = [64, 96, 160, 320];

/// Over what is locked.
pub fn hatch() -> Background {
    pattern_slash(theme::faded(0xffffff, 0.16), 1.0, 7.0)
}

/// Fill, name and wave of a kind.
fn colours(kind: ClipKind) -> (u32, u32, u32) {
    match kind {
        ClipKind::Video => (0x252b33, 0xc9d1da, 0xc9d1da),
        ClipKind::Speech => (0x10302f, 0xa9ddd8, 0x4fb3ab),
        ClipKind::Music => (0x14301f, 0xaadfc0, 0x4fae78),
        ClipKind::Effect => (0x2a2f14, 0xd3dca0, 0x94a347),
        ClipKind::Text => (0x2d2845, 0xd3cbf2, 0xd3cbf2),
        ClipKind::Graphic => (0x372c17, 0xead3a4, 0xead3a4),
        ClipKind::Captions => (0x1d2a42, 0xb9cdf0, 0xb9cdf0),
        ClipKind::Nested => (0x333333, 0xd5d5d5, 0xd5d5d5),
    }
}

pub struct Scene<'a> {
    pub board: &'a Board,
    pub rows: &'a Rows,
    pub scale: Scale,
    pub scroll_y: f32,
    pub selected: &'a HashSet<Id>,
    pub pictures: &'a Entity<Pictures>,
    /// Edges and lanes being dragged look lighter.
    pub lifted: &'a [Id],
    pub beats: &'a BeatMap,
    pub curves: &'a Curves,
    pub blocks: &'a Blocks,
}

pub fn label(
    text: &SharedString,
    at: Point<Pixels>,
    size: f32,
    weight: FontWeight,
    colour: Rgba,
    window: &mut Window,
    cx: &mut App,
) -> Pixels {
    let line = shaped(text, size, weight, colour, window);
    let width = line.width();
    paint_line(&line, at, window, cx);
    width
}

pub fn paint_line(line: &ShapedLine, at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    line.paint(at, px(14.0), TextAlign::Left, None, window, cx)
        .ok();
}

pub fn shaped(
    text: &SharedString,
    size: f32,
    weight: FontWeight,
    colour: Rgba,
    window: &Window,
) -> ShapedLine {
    let mut face = font(theme::FONT);
    face.weight = weight;
    face.features = figures();
    let run = TextRun {
        len: text.len(),
        font: face,
        color: colour.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.clone(), px(size), &[run], None)
}

/// A name cut to a width.
fn short_label(
    text: &SharedString,
    at: Point<Pixels>,
    room: Pixels,
    colour: Rgba,
    window: &mut Window,
    cx: &mut App,
) {
    let line = shaped(text, 11.0, theme::MEDIUM, colour, window);
    if line.width() <= room {
        line.paint(at, px(14.0), TextAlign::Left, None, window, cx)
            .ok();
        return;
    }
    let end = line.index_for_x(room - px(8.0)).unwrap_or(0);
    if end > 0 {
        let cut: SharedString = format!("{}…", text[..end].trim_end()).into();
        label(&cut, at, 11.0, theme::MEDIUM, colour, window, cx);
    }
}

fn dimmed(colour: impl Into<Hsla>, alpha: f32) -> Hsla {
    let colour: Hsla = colour.into();
    colour.opacity(alpha)
}

impl Scene<'_> {
    /// Returns how many clips were painted.
    pub fn paint(&self, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) -> usize {
        let shows = |lane: &usize| {
            let (top, height) = self.rows.get(*lane);
            let top = top - self.scroll_y;
            height > 0.0 && top <= f32::from(area.size.height) && top + height >= 0.0
        };
        let lanes: Vec<usize> = (0..self.board.lanes.len()).filter(shows).collect();
        let looks: Vec<Look> = lanes
            .iter()
            .flat_map(|lane| self.looks(*lane, area))
            .collect();
        window.paint_layer(|window| {
            for lane in &lanes {
                self.paint_hairline(*lane, area, window);
            }
            for look in &looks {
                look.paint_ground(window);
            }
        });
        for look in &looks {
            match look.is_wide() {
                true => look.paint_content(self, window, cx),
                false => look.paint_narrow(self, window, cx),
            }
        }
        window.paint_layer(|window| {
            for look in looks.iter().filter(|look| look.is_wide()) {
                match look.paint_cards(self, window, cx) {
                    true => {
                        let (left, top) = (look.name_left(), look.name_top());
                        look.paint_signs(self, left, top, window, cx);
                    }
                    false => look.paint_name(self, window, cx),
                }
            }
        });
        window.paint_layer(|window| {
            for look in &looks {
                look.paint_marks(window);
            }
        });
        looks.len()
    }

    /// Where a row's top is now, and its height.
    fn row(&self, lane: usize) -> (f32, f32) {
        let (top, height) = self.rows.get(lane);
        (top - self.scroll_y, height)
    }

    fn paint_hairline(&self, lane: usize, area: Bounds<Pixels>, window: &mut Window) {
        let (top, height) = self.row(lane);
        let line = area.origin + point(px(0.0), px(top + height - 1.0));
        let line = Bounds::new(line, size(area.size.width, px(1.0)));
        window.paint_quad(fill(line, theme::HAIRLINE));
    }

    fn looks(&self, index: usize, area: Bounds<Pixels>) -> impl Iterator<Item = Look<'_>> {
        let lane = &self.board.lanes[index];
        let row = self.row(index);
        let end = self.scale.frame(f32::from(area.size.width));
        lane.between(self.scale.frame(0.0), end)
            .iter()
            .map(move |clip| self.look(lane, clip, row, area))
    }

    fn look<'a>(
        &self,
        lane: &'a Lane,
        clip: &'a Clip,
        row: (f32, f32),
        area: Bounds<Pixels>,
    ) -> Look<'a> {
        let at = clip_box(row, &self.scale, clip.start, clip.duration);
        let bounds = Bounds::new(
            area.origin + point(px(at.x), px(at.y)),
            size(px(at.w), px(at.h)),
        );
        let is_lifted = self.lifted.iter().any(|id| id == clip.id());
        let alpha = match (lane.is_off(), is_lifted) {
            (true, _) => 0.4,
            (_, true) => 0.85,
            _ => 1.0,
        };
        Look {
            clip,
            lane,
            bounds,
            visible: bounds.intersect(&area),
            is_selected: self.selected.contains(clip.id()),
            alpha,
        }
    }
}

struct Look<'a> {
    clip: &'a Clip,
    lane: &'a Lane,
    bounds: Bounds<Pixels>,
    visible: Bounds<Pixels>,
    is_selected: bool,
    alpha: f32,
}

/// How far a clip is out of sync with what it is linked to.
pub fn drift_of(board: &Board, clip: &Clip) -> Option<f64> {
    clip.item.link.as_ref()?;
    board.desk().drift(clip.id()).filter(|drift| *drift != 0.0)
}

impl Look<'_> {
    /// Wide enough for more than its colour.
    fn is_wide(&self) -> bool {
        f32::from(self.bounds.size.width) >= BARE_BELOW
    }

    fn is_tall(&self) -> bool {
        f32::from(self.bounds.size.height) >= FLAT_BELOW
    }

    fn paint_ground(&self, window: &mut Window) {
        let (ground, _, _) = colours(self.clip.kind);
        let ground = dimmed(theme::faded(ground, 1.0), self.alpha);
        window.paint_quad(fill(self.bounds, ground).corner_radii(RADIUS));
    }

    fn paint_content(&self, scene: &Scene, window: &mut Window, cx: &mut App) {
        if !self.is_tall() {
            if let Some(place) = self.thumbnail() {
                self.paint_first_picture(self.clip, place, scene, window, cx);
            }
            return;
        }
        let (_, _, wave) = colours(self.clip.kind);
        match self.lane.kind {
            LaneKind::Sound => self.paint_wave(scene, theme::faded(wave, self.alpha), window, cx),
            _ if self.clip.kind == ClipKind::Nested => self.paint_nested(scene, window, cx),
            _ => self.paint_film(scene, window, cx),
        }
        self.paint_beats(scene, window);
        self.paint_ducking(scene, window);
    }

    fn paint_narrow(&self, scene: &Scene, window: &mut Window, cx: &mut App) {
        if self.lane.kind == LaneKind::Sound && self.is_tall() {
            let (_, _, wave) = colours(self.clip.kind);
            self.paint_shape(scene, theme::faded(wave, self.alpha), window, cx);
        }
        if self.bounds.size.width >= px(SLIVER) {
            let played = scene.board.shown_by(self.clip.id()).first();
            let clip = played.unwrap_or(self.clip);
            self.paint_first_picture(clip, self.bounds, scene, window, cx);
        }
    }

    fn paint_marks(&self, window: &mut Window) {
        if self.lane.is_locked() || self.clip.is_locked() {
            window.paint_quad(fill(self.bounds, hatch()).corner_radii(RADIUS));
        }
        if self.is_selected {
            let ring = outline(self.bounds, theme::ACCENT, BorderStyle::Solid);
            window.paint_quad(ring.border_widths(px(1.5)).corner_radii(RADIUS));
        }
    }

    /// The name stays at the left edge that shows.
    fn paint_name(&self, scene: &Scene, window: &mut Window, cx: &mut App) {
        let left = self.name_left();
        let top = self.name_top();
        let right = self.paint_signs(scene, left, top, window, cx);
        let room = right - left;
        if room > px(12.0) {
            let at = point(left, top);
            short_label(&self.clip.name, at, room, self.ink(), window, cx);
        }
    }

    fn name_left(&self) -> Pixels {
        let left = self.visible.left() + px(7.0);
        let thumbnail = self.thumbnail().filter(|_| !self.is_tall());
        thumbnail.map_or(left, |place| left.max(place.right() + px(6.0)))
    }

    fn name_top(&self) -> Pixels {
        match self.is_tall() {
            true => self.bounds.top() + px(1.5),
            false => self.bounds.center().y - px(7.0),
        }
    }

    fn ink(&self) -> Rgba {
        let (_, name, _) = colours(self.clip.kind);
        match self.is_selected {
            true => theme::WHITE,
            false => theme::faded(name, self.alpha),
        }
    }

    fn body(&self) -> Bounds<Pixels> {
        let strip = point(px(0.0), px(NAME_STRIP));
        Bounds::from_corners(self.bounds.origin + strip, self.bounds.bottom_right())
    }

    /// Where a low clip shows its first picture, before its name.
    fn thumbnail(&self) -> Option<Bounds<Pixels>> {
        let has_picture = matches!(self.lane.kind, LaneKind::Main | LaneKind::Picture);
        let media = self.clip.media.as_ref().filter(|_| has_picture)?;
        let height = self.bounds.size.height;
        let width = (height * shape_of(media)).min(self.bounds.size.width);
        Some(Bounds::new(self.bounds.origin, size(width, height)))
    }

    /// The picture a clip starts with, as large as it has to be to fill its place.
    fn paint_first_picture(
        &self,
        clip: &Clip,
        place: Bounds<Pixels>,
        scene: &Scene,
        window: &mut Window,
        cx: &mut App,
    ) {
        let is_sound = self.lane.kind == LaneKind::Sound;
        let Some(media) = clip.media.as_ref().filter(|_| !is_sound) else {
            return;
        };
        if place.intersect(&self.visible).is_empty() {
            return;
        }
        let seconds = match media.kind {
            MediaKind::Image => 0.0,
            _ => (Source::of(clip).frame(0.0) / scene.board.fps).floor(),
        };
        let shape = shape_of(media);
        let height = place.size.height.max(place.size.width / shape);
        let pixels = picture_height(f32::from(height) * window.scale_factor());
        let picture = scene.pictures.update(cx, |pictures, cx| {
            pictures.frame(&media.id, seconds, pixels, cx)
        });
        if let Some(picture) = picture {
            let whole = Bounds::centered_at(place.center(), size(height * shape, height));
            let round = |is_end: bool| if is_end { RADIUS } else { px(0.0) };
            let right = round(place.right() >= self.bounds.right());
            let corners = Corners {
                top_left: RADIUS,
                bottom_left: RADIUS,
                top_right: right,
                bottom_right: right,
            };
            self.paint_picture((place, whole), corners, picture, window);
        }
    }

    /// The pictures of the clips that a sequence plays, each over its part of the block.
    fn paint_nested(&self, scene: &Scene, window: &mut Window, cx: &mut App) {
        let per_frame = scene.scale.per_frame;
        let trimmed = self.clip.source_in - self.clip.item.in_frame.unwrap_or(0.0);
        for clip in scene.board.shown_by(self.clip.id()) {
            let left = self.bounds.left() + px(((clip.start - trimmed) * per_frame) as f32);
            let width = px((clip.duration * per_frame) as f32);
            let part = Bounds::new(
                point(left, self.bounds.top()),
                size(width, self.bounds.size.height),
            );
            let bounds = part.intersect(&self.bounds);
            let visible = bounds.intersect(&self.visible);
            if visible.is_empty() {
                continue;
            }
            let look = Look {
                clip,
                lane: self.lane,
                bounds,
                visible,
                is_selected: false,
                alpha: self.alpha,
            };
            look.paint_film(scene, window, cx);
        }
    }

    /// Frames in the media's shape side by side. They are counted from the media's start, so they
    /// stay where they are while the clip is trimmed.
    fn paint_film(&self, scene: &Scene, window: &mut Window, cx: &mut App) {
        let Some(media) = &self.clip.media else {
            return;
        };
        let body = self.body();
        let height = f32::from(body.size.height);
        let step = height * shape_of(media);
        let speed = self.clip.speed();
        let is_still = media.kind == MediaKind::Image;
        let source_per_point = speed / scene.scale.per_frame / scene.board.fps;
        let source = Source::of(self.clip);
        if !source.is_even(self.clip) {
            self.paint_uneven_film(&source, (body, step), scene, window, cx);
            return;
        }
        let first = match is_still {
            true => 0.0,
            false => (self.clip.source_in / scene.board.fps / source_per_point) as f32,
        };
        let shown = body.intersect(&self.visible);
        let from = f32::from(shown.left() - body.left()) + first;
        let to = f32::from(shown.right() - body.left()) + first;
        let pixels = picture_height(height * window.scale_factor());
        let grid = time_grid(f64::from(step) * source_per_point);
        for tile in (from / step).floor() as i32..=(to / step).floor() as i32 {
            let start = f64::from(tile as f32 * step) * source_per_point;
            let seconds = match is_still {
                true => 0.0,
                false => (start / grid).round() * grid,
            };
            let picture = scene.pictures.update(cx, |pictures, cx| {
                pictures.frame(&media.id, seconds, pixels, cx)
            });
            let Some(picture) = picture else { continue };
            let left = body.left() + px(tile as f32 * step - first);
            let whole = Bounds::new(point(left, body.top()), size(px(step), body.size.height));
            self.paint_tile(whole, body, picture, window);
        }
    }

    /// Frames counted from the clip's start, each of the moment that plays there: for a ramp, a
    /// loop, a held last frame and a clip that plays backwards.
    fn paint_uneven_film(
        &self,
        source: &Source,
        (body, step): (Bounds<Pixels>, f32),
        scene: &Scene,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(media) = &self.clip.media else {
            return;
        };
        let per_frame = scene.scale.per_frame;
        let shown = body.intersect(&self.visible);
        let from = f32::from(shown.left() - body.left());
        let to = f32::from(shown.right() - body.left());
        let pixels = picture_height(f32::from(body.size.height) * window.scale_factor());
        let grid = time_grid(f64::from(step) / per_frame / scene.board.fps);
        for tile in (from / step).floor() as i32..=(to / step).floor() as i32 {
            let across = tile as f32 * step;
            let seconds = source.frame(f64::from(across) / per_frame) / scene.board.fps;
            let seconds = (seconds / grid).floor() * grid;
            let picture = scene.pictures.update(cx, |pictures, cx| {
                pictures.frame(&media.id, seconds, pixels, cx)
            });
            let Some(picture) = picture else { continue };
            let at = point(body.left() + px(across), body.top());
            let whole = Bounds::new(at, size(px(step), body.size.height));
            self.paint_tile(whole, body, picture, window);
        }
    }

    fn paint_tile(
        &self,
        whole: Bounds<Pixels>,
        body: Bounds<Pixels>,
        picture: Arc<gpui::RenderImage>,
        window: &mut Window,
    ) {
        let part = whole.intersect(&body);
        let round = |is_end: bool| if is_end { RADIUS } else { px(0.0) };
        let corners = Corners {
            top_left: px(0.0),
            top_right: px(0.0),
            bottom_left: round(part.left() <= body.left()),
            bottom_right: round(part.right() >= body.right()),
        };
        self.paint_picture((part, whole), corners, picture, window);
    }

    /// The part of a picture that shows.
    fn paint_picture(
        &self,
        (part, whole): (Bounds<Pixels>, Bounds<Pixels>),
        corners: Corners<Pixels>,
        picture: Arc<gpui::RenderImage>,
        window: &mut Window,
    ) {
        window
            .paint_image(part, whole, corners, picture, 0, false)
            .ok();
        if self.alpha < 1.0 {
            window.paint_quad(fill(part, dimmed(theme::LANE, 1.0 - self.alpha)));
        }
    }

    fn paint_wave(&self, scene: &Scene, colour: Rgba, window: &mut Window, cx: &mut App) {
        self.paint_shape(scene, colour, window, cx);
        let is_tall = f32::from(self.bounds.size.height) >= LINE_FROM;
        if is_tall && self.clip.media.is_some() {
            self.paint_volume(self.body(), scene, window);
        }
    }

    fn paint_shape(&self, scene: &Scene, colour: Rgba, window: &mut Window, cx: &mut App) {
        let Some(media) = &self.clip.media else {
            return;
        };
        let peaks = scene
            .pictures
            .update(cx, |pictures, cx| pictures.peaks(&media.id, cx));
        let body = self.body();
        if let Some(peaks) = peaks {
            let shape = self.wave_shape(&peaks, body, scene);
            if let Some(shape) = shape {
                let mask = ContentMask {
                    bounds: self.visible,
                };
                window.with_content_mask(Some(mask), |window| window.paint_path(shape, colour));
            }
        }
    }

    /// The line of a sound at its own volume from start to end stays in the background.
    fn has_volume(&self) -> bool {
        let item = &self.clip.item;
        let has_keys = item.gain_keys.as_ref().is_some_and(|keys| !keys.is_empty());
        let moves = [item.fade_in, item.fade_out, item.gain_db];
        has_keys || moves.into_iter().flatten().any(|value| value != 0.0)
    }

    fn wave_shape(&self, peaks: &Peaks, body: Bounds<Pixels>, scene: &Scene) -> Option<gpui::Path> {
        let shown = body.intersect(&self.visible);
        let (from, to) = (shown.left(), shown.right());
        let count = f32::from(to - from).ceil() as usize;
        if count < 2 {
            return None;
        }
        let per_point = 1.0 / scene.scale.per_frame;
        let first = f64::from(f32::from(from - body.left())) * per_point;
        let to_peak = peaks.per_second / scene.board.fps;
        let clip_source = Source::of(self.clip);
        let half = f32::from(body.size.height) / 2.0 - 1.5;
        let middle = body.center().y;
        let longest = (per_point * to_peak * 40.0) as usize + 1;
        let own = 10_f32.powf(self.clip.item.gain_db.unwrap_or(0.0) as f32 / 20.0);
        let boost = peaks.boost(own);
        let height_at = |x: usize| {
            let local = first + x as f64 * per_point;
            if clip_source.is_silent(local) {
                return None;
            }
            let source = |local: f64| (clip_source.frame(local) * to_peak) as usize;
            let (one, other) = (source(local), source(local + per_point));
            let start = one.min(other);
            let is_short = one.abs_diff(other) <= longest;
            let end = if is_short { one.max(other) } else { start };
            let end = end.max(start + 1).min(peaks.values.len());
            let loudest = peaks.values.get(start.min(end)..end)?.iter().max()?;
            let gain = gain_at(&self.clip.item, local) as f32;
            Some((f32::from(*loudest) / 255.0 * gain * boost).min(1.0) * half)
        };
        let heights: Vec<f32> = (0..=count)
            .map(|x| height_at(x).unwrap_or(0.0).max(0.4))
            .collect();
        let place = |x: usize, height: f32| point(from + px(x as f32), middle + px(height));
        let mut path = PathBuilder::fill();
        path.move_to(place(0, -heights[0]));
        for (x, height) in heights.iter().enumerate().skip(1) {
            path.line_to(place(x, -height));
        }
        for (x, height) in heights.iter().enumerate().rev() {
            path.line_to(place(x, *height));
        }
        path.close();
        path.build().ok()
    }

    /// The line of the volume with a handle at each key and at the ends of the fades.
    fn paint_volume(&self, body: Bounds<Pixels>, scene: &Scene, window: &mut Window) {
        let item = &self.clip.item;
        let x_at = |local: f64| body.left() + px((local * scene.scale.per_frame) as f32);
        let y_at = |local: f64, is_silent: bool| match is_silent {
            true => body.bottom() - px(1.0),
            false => body.top() + body.size.height * level_of(decibels_at(item, local)) as f32,
        };
        let (rise, fall) = (item.fade_in.unwrap_or(0.0), item.fade_out.unwrap_or(0.0));
        let end = item.duration;
        let mut handles: Vec<f64> = item
            .gain_keys
            .iter()
            .flatten()
            .map(|key| key.frame)
            .collect();
        handles.extend((rise > 0.0).then_some(rise));
        handles.extend((fall > 0.0).then_some(end - fall));
        handles.sort_by(f64::total_cmp);
        let mut line = PathBuilder::stroke(px(1.25));
        line.move_to(point(body.left(), y_at(0.0, rise > 0.0)));
        for local in &handles {
            line.line_to(point(x_at(*local), y_at(*local, false)));
        }
        line.line_to(point(body.right(), y_at(end, fall > 0.0)));
        let mask = ContentMask {
            bounds: self.visible,
        };
        window.with_content_mask(Some(mask), |window| {
            if let Ok(line) = line.build() {
                let ink = if self.has_volume() { 0.75 } else { 0.3 };
                window.paint_path(line, theme::faded(0xffffff, ink * self.alpha));
            }
            for local in &handles {
                let at = point(x_at(*local), y_at(*local, false));
                let dot = Bounds::centered_at(at, size(px(8.0), px(8.0)));
                window.paint_quad(fill(dot, theme::WHITE).corner_radii(px(4.0)));
            }
        });
    }
}

/// Width by height.
fn shape_of(media: &Media) -> f32 {
    let probe = media.probe.as_ref();
    let sides = probe.and_then(|probe| Some((probe.width?, probe.height?)));
    match sides {
        Some((width, height)) if width > 0.0 && height > 0.0 => (width / height) as f32,
        _ => 16.0 / 9.0,
    }
}

fn picture_height(wanted: f32) -> u32 {
    let mut heights = PICTURE_HEIGHTS.into_iter();
    let fits = heights.find(|it| *it as f32 >= wanted * 0.8);
    fits.unwrap_or(PICTURE_HEIGHTS[3])
}

/// Pictures are asked for at these steps, so that a zoom finds most of them again.
fn time_grid(seconds: f64) -> f64 {
    let grid = 2_f64.powf(seconds.log2().floor() - 1.0);
    grid.clamp(1.0 / 32.0, 64.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_asked_for_at_steps_well_under_a_tile() {
        assert_eq!(time_grid(1.6), 0.5);
        assert_eq!(time_grid(0.001), 1.0 / 32.0);
        assert_eq!(time_grid(1.0), 0.5);
        assert_eq!(time_grid(10_000.0), 64.0);
    }
}
