//! How the pointer looks over the lanes.

use gpui::{App, CursorStyle};

use super::Lanes;
use crate::stage::Tool;
use crate::timeline::drag::Kind;
use crate::timeline::geometry::Target;
use crate::timeline::sound_line::Part;
use crate::timeline::zooms::ZoomPart;

impl Lanes {
    pub(super) fn cursor(&self, cx: &App) -> CursorStyle {
        if let Some(drag) = &self.drag {
            return match drag.kind {
                Kind::Trim { .. }
                | Kind::Slip { .. }
                | Kind::Roll { .. }
                | Kind::Stretch { .. } => CursorStyle::ResizeLeftRight,
                Kind::Sound(ref hold) => cursor_of(hold.part),
                Kind::Marquee { .. } => CursorStyle::Arrow,
                Kind::Move { .. } | Kind::Copy { .. } if !drag.is_real => CursorStyle::PointingHand,
                Kind::Copy { .. } => CursorStyle::DragCopy,
                Kind::Key { .. } => CursorStyle::PointingHand,
                Kind::Zoom(ref held) if held.part != ZoomPart::Body => CursorStyle::ResizeLeftRight,
                _ => CursorStyle::ClosedHand,
            };
        }
        match (self.models.stage.read(cx).tool, &self.hover) {
            (Tool::Hand, _) => CursorStyle::OpenHand,
            (Tool::Blade, _) => CursorStyle::Crosshair,
            (Tool::Slip | Tool::Roll, Some(Target::Clip { .. })) => CursorStyle::ResizeLeftRight,
            (
                _,
                Some(
                    Target::Trim { .. }
                    | Target::Transition { is_edge: true, .. }
                    | Target::Zoom {
                        part: ZoomPart::Edge(_),
                        ..
                    },
                ),
            ) => CursorStyle::ResizeLeftRight,
            (Tool::Select, Some(Target::Sound { part, .. })) => cursor_of(*part),
            (_, Some(_)) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        }
    }
}

fn cursor_of(part: Part) -> CursorStyle {
    match part {
        Part::Line => CursorStyle::ResizeUpDown,
        Part::Key(_) => CursorStyle::PointingHand,
        Part::Fade(_) => CursorStyle::ResizeLeftRight,
    }
}
