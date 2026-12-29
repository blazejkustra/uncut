//! The elements of a graphic under its clip: a block for each, in rows. A block moves its element
//! in time and its edges change when it comes and goes.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::{
    AnyElement, App, Context, CursorStyle, DispatchPhase, InteractiveElement as _, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Point,
    Render, Role, ScrollEvent, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    canvas, div, px,
};
use uncut_model::{Id, Object};
use uncut_script::{ElementBlock, ElementKind, FoundElements, GraphicElement, element_blocks};

use super::board::{Board, Clip};
use super::drag::SLACK;
use super::geometry::{BARE_BELOW, ELEMENT_ROW, Edge, INSET, MOST_ELEMENT_ROWS, Rows, Scale};
use super::plan::{Plan, Planned, Snap, change_element, moved_span, pull, reset_element};
use crate::assets::Icon;
use crate::desk::Models;
use crate::menus::{Act, key_text};
use crate::parts::{Button, Entry, Item, Popups, go_home, words};
use crate::stage::Tool;
use crate::theme;

/// Width of the ends of a block that take hold of an edge.
const GRIP: f32 = 6.0;
/// A clip narrower than this has no button for its rows.
const FOLD_FROM: f32 = 64.0;
/// How far into an element the playhead goes, past the way it comes in.
const INTO: f64 = 15.0;

struct Held {
    item: Id,
    found: Arc<FoundElements>,
    block: ElementBlock,
    edge: Option<Edge>,
    from: Pixels,
    snap: Option<Snap>,
    is_real: bool,
    plan: Option<Planned>,
}

impl Held {
    fn key(&self) -> &str {
        &self.found.elements[self.block.element].key
    }

    fn plan_at(&self, board: &Board, scale: Scale, event: &MouseMoveEvent) -> Planned {
        let mut by = scale.frames((event.position.x - self.from).into()).round();
        let snap = self.snap.as_ref().filter(|_| !event.modifiers.platform);
        let edges = match self.edge {
            None => vec![self.block.from, self.block.to],
            Some(Edge::Start) => vec![self.block.from],
            Some(Edge::End) => vec![self.block.to],
        };
        let near = snap.and_then(|snap| snap.nearest(edges.iter().map(|edge| edge + by)));
        by += near.map_or(0.0, |near| near.shift);
        let clip = board.clip(&self.item);
        let clip = clip.ok_or("That item isn't in the project any more.")?;
        let span = moved_span(&clip.item, &self.block, self.edge, by);
        change_element(board, &self.item, &self.found, self.key(), span, "Retime")
    }
}

pub struct ElementRows {
    models: Models,
    held: Option<Held>,
    /// How far the rows of an item are scrolled.
    scrolls: HashMap<Id, f32>,
}

/// One graphic with its rows, as it is drawn.
struct Shown<'a> {
    board: &'a Board,
    clip: &'a Clip,
    found: &'a Arc<FoundElements>,
    scale: Scale,
    is_locked: bool,
    chosen: Option<&'a str>,
}

fn rows_in(blocks: &[ElementBlock]) -> usize {
    blocks.iter().map(|block| block.row + 1).max().unwrap_or(0)
}

/// The ground and the letters of a kind of element.
fn colours(kind: ElementKind) -> (u32, u32) {
    match kind {
        ElementKind::Text => (0x3a3218, 0xf0dca6),
        ElementKind::Image => (0x1f3340, 0xb9d6e6),
        ElementKind::Drawing => (0x2b3020, 0xd2dcb0),
        ElementKind::Box => (0x2f2f36, 0xd5d5de),
    }
}

/// Moves the playhead into an element that was just chosen, unless it is there.
pub fn seek_into(models: &Models, from: f64, to: f64, cx: &mut App) {
    models.transport.update(cx, |transport, cx| {
        let now = transport.frame().round();
        if now < from || now >= to {
            transport.seek(from + INTO.min(((to - from) / 2.0).floor()), cx);
        }
    });
}

fn set_hidden() -> Object {
    Object::from_iter([("hidden".to_string(), true.into())])
}

/// Hides the chosen element of a graphic. False when none is chosen.
pub fn delete_chosen(models: &Models, window: &mut Window, cx: &mut App) -> bool {
    let picked = models.elements.read(cx).picked(models.session.read(cx));
    let Some((item, found, key)) = picked else {
        return false;
    };
    models
        .elements
        .update(cx, |elements, cx| elements.choose(&item, None, cx));
    models.session.update(cx, |session, cx| {
        if let Some(board) = session.kept_board() {
            let plan = change_element(&board, &item, &found, &key, set_hidden(), "Delete");
            session.edit(plan, window, cx);
        }
    });
    true
}

impl ElementRows {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.stage, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.elements, |_, _, cx| cx.notify())
            .detach();
        Self {
            models,
            held: None,
            scrolls: HashMap::new(),
        }
    }

    /// Gives up a drag. True if there was one.
    pub fn cancel(&mut self, cx: &mut Context<Self>) -> bool {
        let was_held = self.held.take().is_some();
        if was_held {
            self.preview(None, cx);
        }
        was_held
    }

    fn preview(&self, plan: Option<&Plan>, cx: &mut Context<Self>) {
        self.models
            .session
            .update(cx, |session, cx| session.preview(plan, cx));
        cx.notify();
    }

    fn choose(&self, item: &Id, key: &str, cx: &mut Context<Self>) {
        self.models
            .elements
            .update(cx, |elements, cx| elements.choose(item, Some(key), cx));
    }

    fn press(
        &mut self,
        (item, block): (&Id, &ElementBlock),
        edge: Option<Edge>,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        go_home(window, cx);
        cx.stop_propagation();
        let Some(board) = self.models.session.read(cx).kept_board() else {
            return;
        };
        let Some(clip) = board.clip(item) else { return };
        let elements = self.models.elements.read(cx);
        let Some(found) = elements.found(&board.project, &clip.item).cloned() else {
            return;
        };
        self.choose(item, &found.elements[block.element].key, cx);
        let snap = self.snap(&board, clip, &found, block, cx);
        self.held = Some(Held {
            item: item.clone(),
            found,
            block: block.clone(),
            edge,
            from: event.position.x,
            snap,
            is_real: false,
            plan: None,
        });
        cx.notify();
    }

    /// Edges stick to the playhead and to the other elements of the graphic.
    fn snap(
        &self,
        board: &Board,
        clip: &Clip,
        found: &FoundElements,
        block: &ElementBlock,
        cx: &App,
    ) -> Option<Snap> {
        let stage = self.models.stage.read(cx);
        let playhead = self.models.transport.read(cx).frame().round();
        let others = element_blocks(&board.clip(clip.id())?.item, &found.elements);
        let others = others.iter().filter(|it| it.element != block.element);
        let edges = others.flat_map(|it| [it.from, it.to]);
        let targets = std::iter::once(playhead - clip.start).chain(edges);
        stage.snapping.then(|| Snap {
            targets: targets.collect(),
            threshold: pull(stage.scale().per_frame),
        })
    }

    fn drag_to(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(board) = self.models.session.read(cx).kept_board() else {
            return;
        };
        let scale = self.models.stage.read(cx).scale();
        let Some(held) = &mut self.held else { return };
        held.is_real |= (event.position.x - held.from).abs() > px(SLACK);
        if !held.is_real {
            return;
        }
        let plan = held.plan_at(&board, scale, event);
        held.plan = Some(plan.clone());
        self.preview(plan.ok().as_ref(), cx);
    }

    fn release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(held) = self.held.take() else { return };
        cx.notify();
        if let Some(plan) = held.plan {
            self.models
                .session
                .update(cx, |session, cx| session.edit(plan, window, cx));
            return;
        }
        let board = self.models.session.read(cx).kept_board();
        let start = board.and_then(|board| Some(board.clip(&held.item)?.start));
        if let Some(start) = start {
            let (from, to) = (start + held.block.from, start + held.block.to);
            seek_into(&self.models, from, to, cx);
        }
    }

    /// Listens to the whole window while a block is held.
    fn listen(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let moved = this.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        moved.update(cx, |this, cx| this.drag_to(event, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture {
                        this.update(cx, |this, cx| this.release(window, cx));
                    }
                });
            },
        )
        .absolute()
        .size_full()
    }

    fn open_menu(
        &self,
        item: &Id,
        found: &Arc<FoundElements>,
        element: &GraphicElement,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose(item, &element.key, cx);
        let act = |name: &'static str, plan: fn(&Board, &str, &FoundElements, &str) -> Planned| {
            let (session, item) = (self.models.session.clone(), item.clone());
            let (found, key) = (found.clone(), element.key.clone());
            Item::new(name, move |window, cx| {
                session.update(cx, |session, cx| {
                    if let Some(board) = session.kept_board() {
                        session.edit(plan(&board, &item, &found, &key), window, cx);
                    }
                });
            })
        };
        let board = self.models.session.read(cx).kept_board();
        let clip = board.as_ref().and_then(|board| board.clip(item));
        let edits = clip.and_then(|clip| clip.item.elements.as_ref());
        let is_changed = edits.is_some_and(|edits| edits.contains_key(&element.key));
        let same = (!is_changed).then_some("It is as the graphic draws it");
        let delete = act("Delete element", |board, id, found, key| {
            change_element(board, id, found, key, set_hidden(), "Delete")
        });
        let entries = vec![
            act("Reset element", reset_element).disabled(same).into(),
            Entry::Line,
            delete.key(key_text(Act::Delete, cx)).danger().into(),
        ];
        Popups::menu_of(element.name.clone(), at, entries, window, cx);
    }

    fn block(
        &self,
        shown: &Shown,
        block: &ElementBlock,
        down: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let element = &shown.found.elements[block.element];
        let (scale, fps) = (shown.scale, shown.board.fps);
        let (from, to) = (shown.clip.start + block.from, shown.clip.start + block.to);
        let x = scale.x(from) - scale.x(shown.clip.start);
        let width = (scale.x(to) - scale.x(from) - 1.0).max(3.0);
        let is_chosen = shown.chosen == Some(element.key.as_str());
        let (ground, letters) = colours(element.kind);
        let border = match is_chosen {
            true => theme::ACCENT,
            false => theme::faded(letters, 0.22),
        };
        let name = SharedString::from(element.name.clone());
        let id = SharedString::from(format!("{}-{}", shown.clip.id(), element.key));
        let (item, own) = (shown.clip.item.id.clone(), block.clone());
        let (menu_item, found, whole) = (item.clone(), shown.found.clone(), element.clone());
        let grips = (!shown.is_locked && width > 3.0 * GRIP)
            .then(|| [Edge::Start, Edge::End].map(|edge| self.grip(&item, block, edge, cx)));
        let is_locked = shown.is_locked;
        div()
            .id(id)
            .role(Role::Cell)
            .aria_label(format!(
                "{name}, element, {:.1} to {:.1} seconds",
                from / fps,
                to / fps
            ))
            .aria_selected(is_chosen)
            .absolute()
            .left(px(x))
            .top(px(block.row as f32 * ELEMENT_ROW - down))
            .w(px(width))
            .h(px(ELEMENT_ROW - 2.0))
            .flex()
            .items_center()
            .overflow_hidden()
            .rounded(px(3.0))
            .bg(theme::faded(ground, 1.0))
            .border_1()
            .border_color(border)
            .cursor(match is_locked {
                true => CursorStyle::OperationNotAllowed,
                false => CursorStyle::PointingHand,
            })
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event, window, cx| match is_locked {
                    true => cx.stop_propagation(),
                    false => this.press((&item, &own), None, event, window, cx),
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if !is_locked {
                        let at = event.position;
                        this.open_menu(&menu_item, &found, &whole, at, window, cx);
                    }
                }),
            )
            .children((width > BARE_BELOW).then(|| {
                words(name, theme::TINY, theme::faded(letters, 1.0))
                    .px(px(6.0))
                    .truncate()
            }))
            .children(grips.into_iter().flatten())
            .into_any_element()
    }

    fn grip(
        &self,
        item: &Id,
        block: &ElementBlock,
        edge: Edge,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (item, block) = (item.clone(), block.clone());
        let grip = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(GRIP))
            .cursor(CursorStyle::ResizeLeftRight)
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event, window, cx| {
                    this.press((&item, &block), Some(edge), event, window, cx);
                }),
            );
        match edge {
            Edge::Start => grip.left_0(),
            Edge::End => grip.right_0(),
        }
        .into_any_element()
    }

    fn rows(&self, shown: &Shown, room: (f32, f32), cx: &mut Context<Self>) -> Option<AnyElement> {
        let blocks = element_blocks(&shown.clip.item, &shown.found.elements);
        let count = rows_in(&blocks);
        if count == 0 {
            return None;
        }
        let shown_rows = count.min(MOST_ELEMENT_ROWS);
        let deepest = (count - shown_rows) as f32 * ELEMENT_ROW;
        let id = shown.clip.item.id.clone();
        let down = self.scrolls.get(&id).map_or(0.0, |down| down.min(deepest));
        let width = scaled(shown.scale, shown.clip.duration);
        let blocks: Vec<AnyElement> = blocks
            .iter()
            .map(|block| self.block(shown, block, down, cx))
            .collect();
        let rows = div()
            .id(SharedString::from(format!("elements-{id}")))
            .role(Role::Row)
            .aria_label(format!("Elements of {}", shown.clip.name))
            .absolute()
            .left(px(shown.scale.x(shown.clip.start)))
            .top(px(room.0 + INSET))
            .w(px(width))
            .h(px((shown_rows as f32 * ELEMENT_ROW).min(room.1)))
            .overflow_hidden()
            .children(blocks);
        let rows = rows.on_scroll(cx.listener(move |this, event: &ScrollEvent, _, cx| {
            let by = event.delta.pixel_delta(px(16.0));
            if deepest > 0.0 && by.y.abs() > by.x.abs() && !event.modifiers.platform {
                cx.stop_propagation();
                let now = (down - f32::from(by.y)).clamp(0.0, deepest);
                this.scrolls.insert(id.clone(), now);
                cx.notify();
            }
        }));
        Some(rows.into_any_element())
    }

    /// Shows or hides the rows of a graphic, at the end of its clip.
    fn fold(&self, shown: &Shown, top: f32, is_folded: bool) -> Option<AnyElement> {
        let clip = shown.clip;
        let end = shown.scale.x(clip.end());
        if scaled(shown.scale, clip.duration) < FOLD_FROM {
            return None;
        }
        let (elements, id) = (self.models.elements.clone(), clip.item.id.clone());
        let (icon, name) = match is_folded {
            true => (Icon::ChevronRight, "Show the elements"),
            false => (Icon::ChevronDown, "Hide the elements"),
        };
        let id_of = SharedString::from(format!("fold-{id}"));
        let button = Button::icon(id_of, icon, name)
            .height(16.0)
            .icon_size(12.0)
            .on_press(move |_, _, cx| {
                elements.update(cx, |elements, cx| elements.fold(&id, cx));
            });
        let place = div()
            .absolute()
            .left(px(end - 20.0))
            .top(px(top + INSET + 1.0))
            .occlude()
            .child(button);
        Some(place.into_any_element())
    }

    fn graphics(
        &self,
        board: &Board,
        rows: &Rows,
        scale: Scale,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let stage = self.models.stage.read(cx);
        let (down, width, height) = (stage.scroll_y, stage.width, stage.height);
        let is_picking = stage.tool == Tool::Select;
        let (from, to) = (scale.frame(0.0), scale.frame(width));
        let models = self.models.clone();
        let mut drawn = Vec::new();
        for (index, lane) in board.lanes.iter().enumerate() {
            let (top, _) = rows.get(index);
            let room = rows.elements(index);
            if top - down > height || room.0 + room.1 - down < 0.0 {
                continue;
            }
            for clip in lane.between(from, to) {
                let elements = models.elements.read(cx);
                let Some(found) = elements.found(&board.project, &clip.item).cloned() else {
                    continue;
                };
                let is_folded = elements.is_folded(clip.id());
                let chosen = elements.chosen(clip.id(), models.session.read(cx));
                let chosen = chosen.map(str::to_string);
                let shown = Shown {
                    board,
                    clip,
                    found: &found,
                    scale,
                    is_locked: lane.is_locked() || !is_picking,
                    chosen: chosen.as_deref(),
                };
                drawn.extend(self.fold(&shown, top - down, is_folded));
                if !is_folded {
                    drawn.extend(self.rows(&shown, (room.0 - down, room.1), cx));
                }
            }
        }
        drawn
    }
}

fn scaled(scale: Scale, frames: f64) -> f32 {
    (frames * scale.per_frame) as f32
}

impl Render for ElementRows {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let board = self.models.session.read(cx).board();
        let stage = self.models.stage.read(cx);
        let scale = stage.scale();
        let rows = board.as_ref().map(|board| stage.rows(board));
        let graphics = match (&board, &rows) {
            (Some(board), Some(rows)) => self.graphics(board, rows, scale, cx),
            _ => Vec::new(),
        };
        let listens = self.held.is_some().then(|| self.listen(cx));
        div()
            .absolute()
            .size_full()
            .overflow_hidden()
            .children(graphics)
            .children(listens)
    }
}
