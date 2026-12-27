//! What the pointer does with the keys of the open lanes and with their marks on the clips.

use gpui::{
    App, Context, InteractiveElement as _, IntoElement, MouseDownEvent, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, accesskit, div, px,
};
use uncut_model::Id;

use super::Lanes;
use crate::menus::{Act, key_text};
use crate::parts::{Entry, Item, Popups};
use crate::session::Pick;
use crate::stage::PickedKey;
use crate::timeline::board::Board;
use crate::timeline::curves::{Axis, Curve, Found, eases, is_inside};
use crate::timeline::drag::{Drag, Kind};
use crate::timeline::geometry::marks_of;
use crate::timeline::plan::{Planned, add_knot, ease_knot, remove_knot};

/// Half of a key, for VoiceOver.
const KNOB: f64 = 6.0;

impl Lanes {
    /// The frame, when an item has a key there.
    pub(super) fn lit_at(&self, frame: f64, cx: &App) -> Option<f64> {
        let board = self.board(cx)?;
        let has_key = board.lanes.iter().any(|lane| {
            let under = lane.between(frame, frame).iter();
            let mut under = under.filter(|clip| clip.holds(frame));
            under.any(|clip| marks_of(clip).contains(&(frame - clip.start)))
        });
        has_key.then_some(frame)
    }

    /// A press on a key takes hold of it. On an empty place it moves the playhead, and with ⌥ or
    /// a second click it adds a key.
    pub(super) fn press_curve(
        &mut self,
        board: &Board,
        (lane, row): (usize, usize),
        key: Option<Found>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(curve) = self.curve(board, lane, row, cx) else {
            return;
        };
        let Some(found) = key else {
            self.press_space(board, lane, curve, event, window, cx);
            return;
        };
        let clip = &board.lanes[lane].clips[found.clip];
        let id = clip.item.id.clone();
        self.take_key(&id, curve, clip.start, found.knot.frame, cx);
        let snap = self.snap(board, &[], cx);
        let own = clip.start + found.knot.frame;
        let snap = snap.map(|mut snap| {
            snap.targets.retain(|target| *target != own);
            snap
        });
        let kind = Kind::Key {
            axis: Axis::new(curve, board, clip),
            id,
            curve,
            knot: found.knot,
            to: (found.knot.frame, found.knot.value),
        };
        let from = self.content(event.position, cx);
        self.drag = Some(Drag::new(kind, from, event.position, snap));
    }

    fn curve(&self, board: &Board, lane: usize, row: usize, cx: &App) -> Option<Curve> {
        self.rows(board, cx).curves(lane).get(row).copied()
    }

    fn take_key(&self, id: &Id, curve: Curve, start: f64, frame: f64, cx: &mut Context<Self>) {
        self.models
            .session
            .update(cx, |session, cx| session.select(id, Pick::Only, false, cx));
        let picked = PickedKey {
            item: id.clone(),
            curve,
            frame,
        };
        self.models
            .stage
            .update(cx, |stage, cx| stage.pick_key(Some(picked), cx));
        self.models
            .transport
            .update(cx, |transport, cx| transport.seek(start + frame, cx));
    }

    fn press_space(
        &self,
        board: &Board,
        lane: usize,
        curve: Curve,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let x = self.local(event.position, cx).0;
        let frame = self.scale(cx).frame(x).floor();
        let adds = event.modifiers.alt || event.click_count == 2;
        let clip = board.lanes[lane].clips.iter().find(|it| it.holds(frame));
        if let Some(clip) = clip.filter(|_| adds) {
            let local = frame - clip.start;
            let plan = add_knot(board, clip.id(), curve, local);
            let is_new = plan.is_ok();
            self.edit(plan, window, cx);
            if is_new {
                self.take_key(&clip.item.id, curve, clip.start, local, cx);
            }
            return;
        }
        self.models
            .stage
            .update(cx, |stage, cx| stage.pick_key(None, cx));
        self.models
            .transport
            .update(cx, |transport, cx| transport.seek(frame, cx));
    }

    fn edit(&self, plan: Planned, window: &mut Window, cx: &mut Context<Self>) {
        self.models
            .session
            .update(cx, |session, cx| session.edit(plan, window, cx));
    }

    /// Opens the lanes of the keys at a mark and goes there.
    pub(super) fn press_mark(
        &self,
        board: &Board,
        (lane, clip): (usize, usize),
        frame: f64,
        cx: &mut Context<Self>,
    ) {
        let track = board.lanes[lane].id();
        let clip = &board.lanes[lane].clips[clip];
        let here = Curve::of(&clip.item).into_iter();
        let here: Vec<Curve> = here
            .filter(|curve| curve.knot_at(&clip.item, frame).is_some())
            .collect();
        self.models.stage.update(cx, |stage, cx| {
            for curve in &here {
                if !stage.curves(track).contains(curve) {
                    stage.show_curve(track, *curve, true, cx);
                }
            }
            stage.reveal_curves(board, track);
        });
        if let Some(curve) = here.first() {
            self.take_key(&clip.item.id, *curve, clip.start, frame, cx);
        }
    }

    pub(super) fn open_curve_menu(
        &self,
        board: &Board,
        (lane, row): (usize, usize),
        key: Option<Found>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(curve) = self.curve(board, lane, row, cx) else {
            return;
        };
        let x = self.local(event.position, cx).0;
        let frame = self.scale(cx).frame(x).floor();
        let lane = &board.lanes[lane];
        let mut entries = match key {
            Some(found) => {
                let clip = &lane.clips[found.clip];
                self.take_key(&clip.item.id, curve, clip.start, found.knot.frame, cx);
                self.entries_of(clip.id(), curve, found, cx)
            }
            None => {
                let clip = lane.clips.iter().find(|clip| clip.holds(frame));
                let place = clip.map(|clip| (clip.item.id.clone(), frame - clip.start));
                let nothing = clip.is_none().then_some("There is no item here");
                let add = self.item("Add a key here", move |board| {
                    let (id, local) = place.as_ref().ok_or("There is no item here")?;
                    add_knot(board, id, curve, *local)
                });
                vec![add.disabled(nothing).into()]
            }
        };
        let (stage, track) = (self.models.stage.clone(), lane.track.id.clone());
        entries.push(Entry::Line);
        let close = Item::new("Close this lane", move |_, cx| {
            stage.update(cx, |stage, cx| stage.show_curve(&track, curve, false, cx));
        });
        entries.push(close.into());
        Popups::menu_at(event.position, entries, window, cx);
    }

    /// The open lanes of keys as rows, for VoiceOver.
    pub(super) fn readable_keys(&self, cx: &App) -> Vec<impl IntoElement + use<>> {
        let Some(board) = self.models.session.read(cx).board() else {
            return Vec::new();
        };
        let stage = self.models.stage.read(cx);
        let (rows, scale, down) = (stage.rows(&board), stage.scale(), stage.scroll_y);
        let (width, picked) = (stage.width.max(1.0), stage.picked.clone());
        let (from, to) = scale.around(width);
        let rows = &rows;
        let lanes = (0..board.lanes.len()).flat_map(|lane| {
            let curves = rows.curves(lane).iter().copied().enumerate();
            let place = move |row| rows.curve_row(lane, row);
            curves.map(move |(row, curve)| (lane, curve, place(row)))
        });
        let lanes = lanes.map(|(lane, curve, (top, height))| {
            let name = format!("{} of {}", curve.name(), board.lanes[lane].track.name);
            let (board, picked) = (board.clone(), picked.clone());
            div()
                .id(SharedString::from(format!("keys-{lane}-{}", curve.name())))
                .role(Role::Row)
                .aria_label(name)
                .a11y_synthetic_children(move |builder| {
                    let area = builder.parent_node().bounds().unwrap_or_default();
                    let points = area.width() / f64::from(width);
                    for clip in board.lanes[lane].between(from, to) {
                        for knot in curve.knots(&clip.item).filter(|it| is_inside(clip, it)) {
                            let frame = clip.start + knot.frame;
                            let axis = Axis::new(curve, &board, clip);
                            let x = area.x0 + f64::from(scale.x(frame)) * points;
                            let y = area.y0 + f64::from(axis.y(knot.value)) * points;
                            let mut node = accesskit::Node::new(Role::Cell);
                            node.set_label(format!(
                                "Key, {}, {:.1} seconds",
                                curve.words(knot.value),
                                frame / board.fps
                            ));
                            node.set_selected(picked.as_ref().is_some_and(|it| {
                                it.item == clip.id() && it.curve == curve && it.frame == knot.frame
                            }));
                            node.set_bounds(accesskit::Rect {
                                x0: x - KNOB,
                                y0: y - KNOB,
                                x1: x + KNOB,
                                y1: y + KNOB,
                            });
                            let id = format!("{}-{}", clip.id(), knot.frame);
                            let id = builder.synthetic_node_id(id.as_str());
                            builder.push_child(id, node);
                        }
                    }
                })
                .absolute()
                .left_0()
                .top(px(top - down))
                .w_full()
                .h(px(height))
        });
        lanes.collect()
    }

    fn item(&self, name: &'static str, plan: impl Fn(&Board) -> Planned + 'static) -> Item {
        let session = self.models.session.clone();
        Item::new(name, move |window, cx| {
            session.update(cx, |session, cx| {
                if let Some(board) = session.kept_board() {
                    session.edit(plan(&board), window, cx);
                }
            });
        })
    }

    fn entries_of(&self, id: &str, curve: Curve, found: Found, cx: &App) -> Vec<Entry> {
        let frame = found.knot.frame;
        let mut entries: Vec<Entry> = eases(curve)
            .iter()
            .map(|(ease, name)| {
                let (id, ease) = (id.to_string(), *ease);
                self.item(name, move |board| ease_knot(board, &id, curve, frame, ease))
                    .checked(found.knot.ease == ease)
                    .into()
            })
            .collect();
        if !entries.is_empty() {
            entries.push(Entry::Line);
        }
        let id = id.to_string();
        let key = key_text(Act::Delete, cx);
        let delete = self.item("Delete key", move |board| {
            remove_knot(board, &id, curve, frame)
        });
        entries.push(delete.key(key).danger().into());
        entries
    }
}
