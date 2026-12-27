//! The cuts of the main track and the transitions on them: what is under the pointer, how they are
//! drawn, and which cut a transition that is dragged in would go to.

use std::rc::Rc;

use gpui::{
    App, BorderStyle, Bounds, Context, PathBuilder, Pixels, Window, fill, outline, point, px, size,
};
use uncut_core::plan::{CutFit, seconds_label, transition_info, transition_name};
use uncut_model::Id;

use super::board::{Board, Clip, Lane};
use super::geometry::{Box, Edge, FLAT_BELOW, NAME_STRIP, Scale, Target, clip_box};
use super::overlay::Overlay;
use super::paint::shaped;
use super::plan::{Plan, Planned, trim_to_fit};
use crate::parts::{Popups, Run, Toast};
use crate::session::Session;
use crate::theme;

/// A short one is still wide enough to take hold of.
const LEAST_WIDTH: f32 = 14.0;
/// How far the edges of a transition reach into it and out of it.
const EDGE: (f32, f32) = (5.0, 4.0);
/// A click this near to a cut means the cut.
const NEAR_CUT: f32 = 4.0;

/// Where a transition lies: under the names of the clips it joins.
pub fn transition_box(row: (f32, f32), scale: &Scale, clip: &Clip) -> Option<Box> {
    let length = clip.item.transition_in.as_ref()?.duration;
    let whole = clip_box(row, scale, clip.start - length / 2.0, length);
    let above = match whole.h >= FLAT_BELOW {
        true => NAME_STRIP,
        false => whole.h / 3.0,
    };
    let w = whole.w.max(LEAST_WIDTH);
    Some(Box {
        x: whole.x + (whole.w - w) / 2.0,
        y: whole.y + above,
        w,
        h: whole.h - above,
    })
}

pub fn transition_at(
    lane: (usize, &Lane),
    row: (f32, f32),
    scale: &Scale,
    (x, y): (f32, f32),
) -> Option<Target> {
    let (index, lane) = lane;
    if !lane.is_main() {
        return None;
    }
    let near = lane.clips.iter().enumerate().filter_map(|(clip, it)| {
        let place = transition_box(row, scale, it)?;
        let is_beside = place.x - EDGE.1 <= x && x <= place.x + place.w + EDGE.1;
        (is_beside && y >= place.y).then_some((clip, place))
    });
    let middle = |place: &Box| (place.x + place.w / 2.0 - x).abs();
    let (clip, place) = near.min_by(|a, b| middle(&a.1).total_cmp(&middle(&b.1)))?;
    let inside = (x - place.x).min(place.x + place.w - x);
    Some(Target::Transition {
        lane: index,
        clip,
        is_edge: inside <= EDGE.0.min(place.w / 3.0),
    })
}

/// The cut at an edge of a clip, by the clip after it.
pub fn cut_beside(board: &Board, clip: &Clip, edge: Edge) -> Option<Id> {
    let cuts = board.desk().cuts().into_iter();
    let mut cuts = cuts.filter(|cut| match edge {
        Edge::Start => cut.item == clip.item.id,
        Edge::End => cut.previous == clip.item.id,
    });
    cuts.next().map(|cut| cut.item)
}

pub fn is_near_cut(scale: &Scale, clip: &Clip, edge: Edge, x: f32) -> bool {
    let frame = match edge {
        Edge::Start => clip.start,
        Edge::End => clip.end(),
    };
    (scale.x(frame) - x).abs() <= NEAR_CUT
}

/// "Crossfade, 0.5 s"
pub fn told(module: &str, length: f64, fps: f64) -> String {
    format!(
        "{}, {}",
        transition_name(module),
        seconds_label(length, fps)
    )
}

/// The length a transition gets where nobody asked for one.
pub fn usual_length(module: &str, fps: f64, chosen: Option<f64>) -> Option<f64> {
    let own = transition_info(module).map(|info| info.default_seconds);
    chosen.or(own).map(|seconds| (seconds * fps).round())
}

/// The planner speaks of clips by their ids.
fn with_names(board: &Board, problem: &str) -> String {
    let clips = board.clips().map(|(_, clip)| clip);
    clips.fold(problem.to_string(), |problem, clip| {
        problem.replace(&format!("\"{}\"", clip.id()), &format!("\"{}\"", clip.name))
    })
}

/// The one that is on a cut gives its length to the new one.
fn length_on(board: &Board, id: &str, module: &str, seconds: Option<f64>) -> Option<f64> {
    let there = board.clip(id)?.item.transition_in.as_ref();
    there
        .map(|there| there.duration)
        .or_else(|| usual_length(module, board.fps, seconds))
}

/// A transition on a cut.
pub fn put_transition(board: &Board, id: &str, module: &str, seconds: Option<f64>) -> Planned {
    let length = length_on(board, id, module, seconds);
    let plan = board.desk().set_transition(id, module, length);
    let plan = plan.map_err(|problem| with_names(board, &problem))?;
    Ok(Plan::from(plan))
}

/// What a transition would do on a cut, in a few words for its tile.
pub enum Fit {
    Goes(String),
    Not { short: String, problem: String },
}

/// The length `put_transition` gives there, or why it can't.
pub fn fit_of(board: &Board, id: &str, module: &str, seconds: Option<f64>) -> Fit {
    let desk = board.desk();
    let wanted = length_on(board, id, module, seconds);
    if let CutFit::Misfit { short, problem } = desk.cut_fit(id, module, wanted) {
        let problem = with_names(board, &problem);
        return Fit::Not { short, problem };
    }
    if let Err(problem) = desk.set_transition(id, module, wanted) {
        let short = "Locked".to_string();
        return Fit::Not { short, problem };
    }
    let label = |frames| seconds_label(frames, board.fps);
    let limits = desk.transition_limits(id, module).ok();
    Fit::Goes(match (limits, wanted) {
        (Some(limits), Some(wanted)) if wanted > limits.most => {
            format!("{} at most", label(limits.most))
        }
        (Some(limits), wanted) => label(wanted.unwrap_or(limits.least).max(limits.least)),
        (None, _) => String::new(),
    })
}

/// Puts a transition on a cut. When the clips lack footage for it, the refusal offers to trim them.
pub fn put_on_cut(
    session: &mut Session,
    (id, module): (&str, &str),
    seconds: Option<f64>,
    window: &mut Window,
    cx: &mut Context<Session>,
) {
    let Some(board) = session.kept_board() else {
        return;
    };
    let problem = match put_transition(&board, id, module, seconds) {
        Err(problem) if trimmed(&board, id, module, seconds).is_ok() => problem,
        plan => return session.edit(plan, window, cx),
    };
    session.preview(None, cx);
    let (this, id, module) = (cx.entity(), id.to_string(), module.to_string());
    let trim: Run = Rc::new(move |window, cx| {
        this.update(cx, |session, cx| {
            if let Some(board) = session.kept_board() {
                session.edit(trimmed(&board, &id, &module, seconds), window, cx);
            }
        });
    });
    let toast = Toast::new(problem).action("Trim to fit", trim);
    window.defer(cx, move |window, cx| {
        Popups::toast(toast, window, cx);
    });
}

fn trimmed(board: &Board, id: &str, module: &str, seconds: Option<f64>) -> Planned {
    trim_to_fit(board, id, module, length_on(board, id, module, seconds))
}

/// The cut nearest to a frame that can take a transition, else the nearest one.
pub fn cut_near(board: &Board, module: &str, frame: f64) -> Result<Id, String> {
    let desk = board.desk();
    let nearest = desk
        .nearest_cut(frame)
        .ok_or("Transitions go between two clips on the main track.")?;
    let fits = |item: &str| matches!(desk.cut_fit(item, module, None), CutFit::Fits { .. });
    let away = |at: f64| (at - frame).abs();
    let mut fitting = desk.cuts();
    fitting.retain(|cut| fits(&cut.item));
    let cut = fitting
        .into_iter()
        .min_by(|a, b| away(a.frame).total_cmp(&away(b.frame)));
    Ok(cut.unwrap_or(nearest).item)
}

pub fn drop_transition(board: &Board, module: &str, seconds: Option<f64>, frame: f64) -> Planned {
    let cut = cut_near(board, module, frame)?;
    let length = usual_length(module, board.fps, seconds);
    let plan = board.desk().set_transition(&cut, module, length);
    let plan = plan.map_err(|problem| with_names(board, &problem))?;
    Ok(Plan::from(plan))
}

impl Overlay<'_> {
    /// The transitions of the main track, and a bar on the chosen cut.
    pub fn cuts(
        &self,
        board: &Board,
        chosen: Option<&Id>,
        hover: Option<&Target>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(main) = board.main() else { return };
        let row = self.rows.get(main);
        let is_under =
            |index: usize| matches!(hover, Some(Target::Transition { clip, .. }) if *clip == index);
        for (index, clip) in board.lanes[main].clips.iter().enumerate() {
            let is_chosen = chosen == Some(&clip.item.id);
            match transition_box(row, &self.scale, clip) {
                Some(place) => {
                    let bounds = self.placed(place);
                    if bounds.intersects(&self.area) {
                        let name = clip
                            .item
                            .transition_in
                            .as_ref()
                            .map(|it| it.module.as_str());
                        let looks = (is_chosen, is_under(index));
                        paint_transition(bounds, name.unwrap_or_default(), looks, window, cx);
                    }
                }
                None if is_chosen => self.bare_cut(row, clip, window),
                None => {}
            }
        }
    }

    fn bare_cut(&self, row: (f32, f32), clip: &Clip, window: &mut Window) {
        let place = clip_box(row, &self.scale, clip.start, 0.0);
        let bounds = self.placed(place);
        let middle = bounds.left() - px(0.5);
        let bar = Bounds::new(
            point(middle - px(1.5), bounds.top()),
            size(px(3.0), bounds.size.height),
        );
        window.paint_quad(fill(bar, theme::ACCENT).corner_radii(px(1.5)));
        for y in [bounds.top(), bounds.bottom() - px(3.0)] {
            let foot = Bounds::new(point(middle - px(5.0), y), size(px(10.0), px(3.0)));
            window.paint_quad(fill(foot, theme::ACCENT).corner_radii(px(1.5)));
        }
    }
}

fn paint_transition(
    bounds: Bounds<Pixels>,
    module: &str,
    (is_chosen, is_under): (bool, bool),
    window: &mut Window,
    cx: &mut App,
) {
    let radius = px(3.0);
    let ground = if is_under { 0.62 } else { 0.5 };
    window.paint_quad(fill(bounds, theme::faded(0x000000, ground)).corner_radii(radius));
    let mut wedge = PathBuilder::fill();
    wedge.move_to(bounds.bottom_left());
    wedge.line_to(bounds.bottom_right());
    wedge.line_to(point(bounds.right(), bounds.top()));
    wedge.close();
    if let Ok(wedge) = wedge.build() {
        window.paint_path(wedge, theme::faded(0xffffff, 0.22));
    }
    let (edge, width) = match is_chosen {
        true => (theme::ACCENT, px(1.5)),
        false => (theme::faded(0xffffff, 0.55), px(1.0)),
    };
    window.paint_quad(
        outline(bounds, edge, BorderStyle::Solid)
            .border_widths(width)
            .corner_radii(radius),
    );
    let name = transition_name(module).to_string().into();
    let name = shaped(&name, 11.0, theme::MEDIUM, theme::WHITE, window);
    let fits = name.width() + px(12.0) <= bounds.size.width && bounds.size.height >= px(16.0);
    if fits {
        let at = point(
            bounds.center().x - name.width() / 2.0,
            bounds.center().y - px(7.0),
        );
        super::paint::paint_line(&name, at, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::super::board::tests::board;
    use super::*;
    use serde_json::json;

    fn three_clips() -> Board {
        let clip = |id: &str, from: u32| json!({ "id": id, "type": "clip", "media": "m", "in": from, "duration": 60 });
        board(json!([
            { "id": "main", "kind": "video", "name": "Footage", "role": "main", "items": [
                clip("a", 0), clip("b", 60), clip("c", 0),
            ]},
        ]))
    }

    #[test]
    fn a_dragged_transition_goes_to_the_nearest_cut_that_can_take_it() {
        let board = three_clips();
        let on = |plan: Plan| plan.made(&board).map(|it| Board::new(&it)).unwrap();
        let near_the_second = drop_transition(&board, "transition.crossfade", None, 118.0).unwrap();
        let after = on(near_the_second);
        assert!(after.clip("b").unwrap().item.transition_in.is_some());
        let dip = drop_transition(&board, "transition.dip-to-black", Some(0.4), 118.0).unwrap();
        let after = on(dip);
        let transition = after.clip("c").unwrap().item.transition_in.clone().unwrap();
        assert_eq!(transition.duration, 12.0);
    }
}
