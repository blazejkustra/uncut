//! The lanes for VoiceOver.

use std::rc::Rc;

use gpui::{
    App, InteractiveElement as _, IntoElement, Role, StatefulInteractiveElement as _, Styled as _,
    accesskit, div, px,
};

use super::Lanes;
use crate::timeline::board::{Board, Clip};
use crate::timeline::paint::signs_of;

impl Lanes {
    /// The lanes as rows of cells, for VoiceOver.
    pub(super) fn readable(&self, cx: &App) -> Vec<impl IntoElement + use<>> {
        let session = self.models.session.read(cx);
        let Some(board) = session.board() else {
            return Vec::new();
        };
        let selected = Rc::new(session.selected.clone());
        let stage = self.models.stage.read(cx);
        let (rows, scale, down) = (stage.rows(&board), stage.scale(), stage.scroll_y);
        let width = stage.width.max(1.0);
        let (from, to) = scale.around(width);
        let count = board.lanes.len();
        let rows = (0..count).map(|index| {
            let (top, height) = rows.get(index);
            let lane = &board.lanes[index];
            let name = lane.track.name.clone();
            let (board, selected) = (board.clone(), selected.clone());
            div()
                .id(("lane", index))
                .role(Role::Row)
                .aria_label(format!("{}, {name}", lane.number))
                .aria_row_index(index + 1)
                .a11y_synthetic_children(move |builder| {
                    let area = builder.parent_node().bounds().unwrap_or_default();
                    let points = area.width() / f64::from(width);
                    for clip in board.lanes[index].between(from, to) {
                        let mut node = accesskit::Node::new(Role::Cell);
                        node.set_label(spoken(&board, clip));
                        node.set_selected(selected.contains(&clip.item.id));
                        let x = |frame| area.x0 + f64::from(scale.x(frame)) * points;
                        node.set_bounds(accesskit::Rect {
                            x0: x(clip.start),
                            y0: area.y0,
                            x1: x(clip.end()),
                            y1: area.y1,
                        });
                        let id = builder.synthetic_node_id(clip.id());
                        builder.push_child(id, node);
                    }
                })
                .absolute()
                .left_0()
                .top(px(top - down))
                .w_full()
                .h(px(height))
        });
        rows.collect()
    }
}

/// "The lighthouse, clip, 10.6 to 14.0 seconds, linked".
fn spoken(board: &Board, clip: &Clip) -> String {
    let at = |frame: f64| format!("{:.1}", frame / board.fps);
    let linked = match board.mates(clip.id()).is_empty() {
        true => "",
        false => ", linked",
    };
    let (kind, from, to) = (clip.kind.name(), at(clip.start), at(clip.end()));
    let signs = signs_of(board, clip).into_iter();
    let signs: String = signs.map(|(_, name)| format!(", {name}")).collect();
    format!(
        "{}, {kind}, {from} to {to} seconds{linked}{signs}",
        clip.name
    )
}
