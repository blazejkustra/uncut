//! What stands at the end of a clip: how far it drifted or how fast it plays, and small signs for
//! reversed, muted and locked.

use gpui::{
    App, Bounds, Pixels, Point, SharedString, TransformationMatrix, Window, fill, point, px, size,
};
use uncut_core::plan::drift_label;

use super::{Look, Scene, drift_of, paint_line, shaped};
use crate::assets::Icon;
use crate::number;
use crate::theme;
use crate::timeline::board::{Board, Clip, ClipKind};

const SIGN: f32 = 10.0;
const BETWEEN: f32 = 4.0;
/// What the name keeps beside the signs.
const NAME_KEEPS: f32 = 24.0;

/// The sound of a clip can be off because an item linked to it plays it.
fn is_muted(board: &Board, clip: &Clip) -> bool {
    let is_sound = |kind| matches!(kind, ClipKind::Speech | ClipKind::Music | ClipKind::Effect);
    let plays_beside = || {
        let mates = board.mates(clip.id()).into_iter();
        let mut mates = mates.filter_map(|mate| board.clip(mate));
        mates.any(|mate| is_sound(mate.kind) && mate.item.mute != Some(true))
    };
    clip.item.mute == Some(true) && (is_sound(clip.kind) || !plays_beside())
}

/// The signs of a clip, with what they say.
pub fn signs_of(board: &Board, clip: &Clip) -> Vec<(Icon, &'static str)> {
    let signs = [
        (clip.item.reverse == Some(true), Icon::Undo, "reversed"),
        (is_muted(board, clip), Icon::Muted, "muted"),
        (clip.is_locked(), Icon::Lock, "locked"),
    ];
    let shown = signs.into_iter().filter(|(is_on, ..)| *is_on);
    shown.map(|(_, icon, name)| (icon, name)).collect()
}

impl Look<'_> {
    /// Returns where the room for the name ends.
    pub(super) fn paint_signs(
        &self,
        scene: &Scene,
        left: Pixels,
        top: Pixels,
        window: &mut Window,
        cx: &mut App,
    ) -> Pixels {
        let end = self.bounds.right() - px(6.0);
        let drift = drift_of(scene.board, self.clip);
        let drift = drift.map(|drift| SharedString::from(drift_label(drift)));
        let colour = self.ink();
        let ink = match drift {
            Some(_) => theme::faded(0xf2994a, self.alpha),
            None => colour,
        };
        let text = drift.or_else(|| self.badge());
        let line = text.map(|text| shaped(&text, 11.0, theme::MEDIUM, ink, window));
        let signs = signs_of(scene.board, self.clip);
        let text = line.iter().map(|line| line.width());
        let widths = text.chain(signs.iter().map(|_| px(SIGN)));
        let width = widths.reduce(|sum, width| sum + width + px(BETWEEN));
        let Some(width) = width else { return end };
        let mut at = point(end - width - px(2.0), top);
        if at.x <= left + px(NAME_KEEPS) {
            return end;
        }
        let name_ends = at.x - px(10.0);
        let pill = Bounds::new(
            at - point(px(4.0), px(0.0)),
            size(width + px(8.0), px(13.0)),
        );
        let dark = theme::faded(0x000000, 0.45 * self.alpha);
        window.paint_quad(fill(pill, dark).corner_radii(px(3.0)));
        if let Some(line) = line {
            paint_line(&line, at, window, cx);
            at.x += line.width() + px(BETWEEN);
        }
        for (icon, _) in signs {
            paint_sign(icon, at + point(px(0.0), px(1.5)), colour, window, cx);
            at.x += px(SIGN + BETWEEN);
        }
        name_ends
    }

    fn badge(&self) -> Option<SharedString> {
        let speed = self.clip.speed();
        if self.clip.item.speed_keys.is_some() {
            return Some("ramp".into());
        }
        number::is_other_speed(speed).then(|| number::speed(speed).into())
    }
}

fn paint_sign(icon: Icon, at: Point<Pixels>, colour: gpui::Rgba, window: &mut Window, cx: &App) {
    let bounds = Bounds::new(at, size(px(SIGN), px(SIGN)));
    let path = icon.path().into();
    let still = TransformationMatrix::unit();
    window
        .paint_svg(bounds, path, None, still, colour.into(), cx)
        .ok();
}
