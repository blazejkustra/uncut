use bytemuck::{Pod, Zeroable};
use uncut_core::transition::{Reveal, RevealShape};
use uncut_scene::kurbo::{Affine, Rect};

/// Where a layer shows, and how strongly. The same as `Cover` in `cover.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct Cover {
    seen: [f32; 4],
    frame: [f32; 4],
    to_item: [f32; 4],
    shift: [f32; 2],
    item_scale: f32,
    radius: f32,
    uncovered: [f32; 4],
    opacity: f32,
    has_uncovered: u32,
    origin: [f32; 2],
    canvas: [f32; 2],
    reveal: u32,
    revealed: f32,
}

impl Cover {
    pub fn of(seen: Rect, opacity: f64) -> Self {
        let edges = edges(seen);
        Self {
            seen: edges,
            frame: edges,
            opacity: opacity as f32,
            ..Self::zeroed()
        }
    }

    /// Rounds the corners of `frame`, which holds what is seen.
    pub fn with_corners(self, frame: Rect, radius: f64) -> Self {
        Self {
            frame: edges(frame),
            radius: radius as f32,
            ..self
        }
    }

    /// Shows only a part of an item, in the item's own pixels. `place` leads from them to the canvas
    /// texture.
    pub fn with_uncovered(self, part: Rect, place: Affine) -> Self {
        let [a, b, c, d, e, f] = place.inverse().as_coeffs().map(|value| value as f32);
        Self {
            to_item: [a, b, c, d],
            shift: [e, f],
            item_scale: uncut_scene::scale_of(place) as f32,
            uncovered: edges(part),
            has_uncovered: 1,
            ..self
        }
    }

    /// Shows only what a transition has uncovered of a canvas texture of this size.
    pub fn with_reveal(self, reveal: Option<Reveal>, (width, height): (u32, u32)) -> Self {
        let Some(reveal) = reveal else { return self };
        Self {
            canvas: [width as f32, height as f32],
            reveal: number_of(reveal.shape),
            revealed: reveal.share as f32,
            ..self
        }
    }

    /// For a texture whose first pixel is this one of the canvas.
    pub fn starting_at(self, (x, y): (f64, f64)) -> Self {
        Self {
            origin: [x as f32, y as f32],
            ..self
        }
    }
}

/// As `uncovered_by` in `cover.wgsl` counts them. 0 is none.
fn number_of(shape: RevealShape) -> u32 {
    match shape {
        RevealShape::Wipe => 1,
        RevealShape::WipeLeft => 2,
        RevealShape::WipeUp => 3,
        RevealShape::WipeDown => 4,
        RevealShape::Iris => 5,
        RevealShape::CircleClose => 6,
        RevealShape::Split => 7,
        RevealShape::SplitHorizontal => 8,
        RevealShape::Box => 9,
        RevealShape::Diamond => 10,
        RevealShape::Diagonal => 11,
        RevealShape::Clock => 12,
        RevealShape::Blinds => 13,
    }
}

fn edges(rect: Rect) -> [f32; 4] {
    [rect.x0, rect.y0, rect.x1, rect.y1].map(|value| value as f32)
}
