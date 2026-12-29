//! The slip view: all of an item's media as a strip under its first and last frame, with a window
//! on the part that plays. It takes the place of the picture until Done or Cancel.

mod look;
mod moves;
mod strip;
mod view;

use std::sync::Arc;

use gpui::{App, Context, Entity, Keystroke, SharedString, Window};
use uncut_core::Timeline;
use uncut_model::{Item, ItemType, JsonField as _, Media, MediaKind, Op, Project, Track};

use self::look::{Span, StripLook};
use self::moves::Moves;
use crate::number;
use crate::pictures::Pictures;
use crate::session::Session;
use crate::stills::{Pair, Side, Stills};
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan;

struct Opened {
    item: Arc<Item>,
    name: SharedString,
    /// The media alone, for the strip.
    film: Arc<Board>,
    is_video: bool,
    moves: Moves,
    look: Option<StripLook>,
    /// Where on the window it is held, in frames of the media.
    grip: Option<f64>,
}

pub struct Slip {
    session: Entity<Session>,
    stills: Entity<Stills>,
    pictures: Entity<Pictures>,
    opened: Option<Opened>,
}

/// Where the window is.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    span: Span,
    /// Where it starts without the moves.
    from: f64,
    problem: Option<SharedString>,
}

impl Slip {
    pub fn new(
        session: Entity<Session>,
        stills: Entity<Stills>,
        pictures: Entity<Pictures>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_in(&session, window, |this, _, window, cx| {
            this.follow_project(window, cx);
        })
        .detach();
        cx.observe(&stills, |_, _, cx| cx.notify()).detach();
        cx.observe(&pictures, |this, _, cx| {
            if this.is_open() {
                cx.notify();
            }
        })
        .detach();
        Self {
            session,
            stills,
            pictures,
            opened: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.opened.is_some()
    }

    fn board(&self, cx: &App) -> Option<Arc<Board>> {
        self.session.read(cx).kept_board()
    }

    /// False for an item that has no media to slip along.
    pub fn open(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(board) = self.board(cx) else {
            return false;
        };
        let Some(opened) = Opened::new(&board, id) else {
            return false;
        };
        self.opened = Some(opened);
        self.show_frames(cx);
        cx.notify();
        true
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.opened.take().is_some() {
            self.stills.update(cx, Stills::clear);
            cx.notify();
        }
    }

    /// The item can change or go while the view is open.
    fn follow_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opened) = &self.opened else { return };
        let id = opened.item.id.clone();
        let board = self.board(cx);
        let now = board.as_ref().and_then(|board| board.clip(&id));
        match now {
            None => self.close(cx),
            Some(clip) if clip.item == opened.item => {}
            Some(_) => {
                let had_moves = opened.moves.has_any();
                if !self.open(&id, cx) {
                    self.close(cx);
                }
                if had_moves {
                    let session = self.session.clone();
                    let words = "This clip changed meanwhile, so its slip starts again.";
                    window.defer(cx, move |window, cx| {
                        session.update(cx, |_, cx| Session::say(words, window, cx));
                    });
                }
            }
        }
    }

    fn place(&self, cx: &App) -> Option<Place> {
        let opened = self.opened.as_ref()?;
        let board = self.board(cx)?;
        let window = board.desk().slip_window(&opened.item.id)?;
        Some(Place {
            span: Span {
                total: window.media_length,
                start: window.start_at(opened.moves.offset),
                length: window.length,
            },
            from: window.from,
            problem: window.problem.clone().map(SharedString::from),
        })
    }

    /// Changes how far the window went, inside the media.
    fn go(&mut self, to: impl FnOnce(f64) -> f64, cx: &mut Context<Self>) {
        let Some(board) = self.board(cx) else { return };
        let Some(opened) = &mut self.opened else {
            return;
        };
        let Some(window) = board.desk().slip_window(&opened.item.id) else {
            return;
        };
        let offset = to(opened.moves.offset);
        let offset = offset.min(window.latest).max(window.earliest) + 0.0;
        if window.problem.is_some() || offset == opened.moves.offset {
            return;
        }
        opened.moves.go(offset);
        self.moved(cx);
    }

    /// Starts the window at the nearest frame of the media the item can reach.
    fn go_to(&mut self, start: f64, cx: &mut Context<Self>) {
        let Some(board) = self.board(cx) else { return };
        let Some(opened) = &self.opened else { return };
        let window = board.desk().slip_window(&opened.item.id);
        if let Some(offset) = window.map(|window| window.slip_to(start)) {
            self.go(|_| offset, cx);
        }
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        let place = self.place(cx);
        if let Some(opened) = &mut self.opened
            && let Some((look, place)) = opened.look.as_mut().zip(place)
        {
            look.follow(place.span);
        }
        self.show_frames(cx);
        cx.notify();
    }

    fn show_frames(&mut self, cx: &mut Context<Self>) {
        let (Some(opened), Some(board)) = (&self.opened, self.board(cx)) else {
            return;
        };
        if !opened.is_video {
            self.stills.update(cx, Stills::clear);
            return;
        }
        let (id, offset) = (&opened.item.id, opened.moves.offset);
        let ops = plan::slip(&board, id, offset).map_or_else(|_| Vec::new(), |plan| plan.ops);
        if let Some(pair) = ends_of(&board, id, ops) {
            self.stills.update(cx, |stills, cx| stills.show(pair, cx));
        }
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        self.change_moves(Moves::undo, cx);
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        self.change_moves(Moves::redo, cx);
    }

    fn change_moves(&mut self, change: fn(&mut Moves), cx: &mut Context<Self>) {
        if let Some(opened) = &mut self.opened {
            change(&mut opened.moves);
            self.moved(cx);
        }
    }

    pub fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(opened), Some(board)) = (&self.opened, self.board(cx)) else {
            return;
        };
        let (id, offset) = (opened.item.id.clone(), opened.moves.offset);
        self.close(cx);
        if offset != 0.0 {
            let plan = plan::slip(&board, &id, offset);
            self.session
                .update(cx, |session, cx| session.edit(plan, window, cx));
        }
    }

    /// While it is open the editor's own keys rest.
    pub fn key(
        &mut self,
        stroke: &Keystroke,
        is_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match stroke.key.as_str() {
            _ if stroke.modifiers.modified() => {}
            "escape" => self.close(cx),
            "enter" => self.done(window, cx),
            "left" => self.nudge(-1.0, is_held, cx),
            "right" => self.nudge(1.0, is_held, cx),
            _ => {}
        }
    }

    fn nudge(&mut self, by: f64, is_held: bool, cx: &mut Context<Self>) {
        if !is_held {
            self.end();
            self.begin();
        }
        self.go(|offset| offset + by, cx);
    }

    fn begin(&mut self) {
        if let Some(opened) = &mut self.opened {
            opened.moves.begin();
        }
    }

    /// The end of a drag or of a held key.
    pub fn end(&mut self) {
        if let Some(opened) = &mut self.opened {
            opened.moves.end();
            opened.grip = None;
        }
    }

    #[cfg(feature = "driver")]
    pub fn told(&self, cx: &App) -> Option<serde_json::Value> {
        let (opened, place) = (self.opened.as_ref()?, self.place(cx)?);
        let look = opened.look.map(|look| look.visible);
        Some(serde_json::json!({
            "item": opened.item.id,
            "offset": opened.moves.offset,
            "start": place.span.start,
            "length": place.span.length,
            "media": place.span.total,
            "visible": look,
            "problem": place.problem,
        }))
    }
}

/// An item's first and last frame as the project is with some edits.
pub fn ends_of(board: &Arc<Board>, id: &str, ops: Vec<Op>) -> Option<Pair> {
    let clip = board.clip(id)?;
    let desk = board.desk();
    let slipped = ops.iter().find_map(|op| match op {
        Op::SlipItem(slip) => Some(slip.frames),
        _ => None,
    });
    let window = desk.slip_window(id);
    let start = window.map_or(clip.source_in, |it| it.start_at(slipped.unwrap_or(0.0)));
    let time = |local: f64| {
        let frame = start + clip.item.source_frames(local);
        SharedString::from(number::timecode_text(frame, board.fps))
    };
    let last = (clip.duration - 1.0).max(0.0);
    let side = |name: &'static str, local: f64| Side {
        name: name.into(),
        time: time(local),
        frame: clip.start + local,
    };
    Some(Pair {
        board: board.clone(),
        ops,
        sides: [side("First frame", 0.0), side("Last frame", last)],
    })
}

impl Opened {
    fn new(board: &Board, id: &str) -> Option<Self> {
        let clip = board.clip(id)?;
        let window = board.desk().slip_window(id)?;
        let media = clip.media.clone()?;
        Some(Self {
            item: clip.item.clone(),
            name: clip.name.clone(),
            film: Arc::new(film_of(&board.project, &media, window.media_length)?),
            is_video: media.kind == MediaKind::Video && clip.item.item_type == ItemType::Clip,
            moves: Moves::default(),
            look: None,
            grip: None,
        })
    }
}

/// A project with nothing but the media, whole.
fn film_of(project: &Project, media: &Media, length: f64) -> Option<Board> {
    use serde_json::json;
    let is_video = media.kind == MediaKind::Video;
    let track = |kind: &str, item: &str, is_there: bool| {
        let name = if is_video { "Voice" } else { "Music" };
        let item = json!({
            "id": item, "type": item, "media": media.id, "in": 0, "start": 0, "duration": length,
        });
        let mut track = json!({
            "id": kind, "kind": kind, "name": name,
            "items": if is_there { vec![item] } else { Vec::new() },
        });
        if kind == "video" {
            track["role"] = "main".into();
        }
        Track::from_value(track).ok().map(Arc::new)
    };
    let sounds = media.probe.as_ref().and_then(|probe| probe.has_audio) != Some(false);
    let mut alone = project.clone();
    alone.tracks = vec![
        track("video", "clip", is_video)?,
        track("audio", "audio", !is_video || sounds)?,
    ];
    Some(Board::new(&Timeline::new(&Arc::new(alone))))
}

/// The last frame before the cut at the end of an item, and the first one after it.
pub fn cut_of(board: &Arc<Board>, id: &str, ops: Vec<Op>) -> Option<Pair> {
    let rolled = ops.iter().find_map(|op| match op {
        Op::RollEdit(roll) => Some(roll.frames),
        _ => None,
    });
    let by = rolled.unwrap_or(0.0);
    let before = board.clip(id)?;
    let cut = before.end();
    let lane = board.lane_of(id)?;
    let after = lane.clips.iter().find(|clip| clip.start == cut)?;
    let side = |clip: &Clip, local: f64, frame: f64| {
        let at = clip.source_in + clip.item.source_frames(local);
        Side {
            name: clip.name.clone(),
            time: number::timecode_text(at, board.fps).into(),
            frame,
        }
    };
    Some(Pair {
        board: board.clone(),
        ops,
        sides: [
            side(before, before.duration + by - 1.0, cut + by - 1.0),
            side(after, by, cut + by),
        ],
    })
}
