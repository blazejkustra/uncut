//! What the keys, the menus and the buttons do.

use std::sync::Arc;

use gpui::{App, Window};
use uncut_core::keys::KeyProperty;
use uncut_model::Id;

use crate::desk::Models;
use crate::keymap::Command;
use crate::menus::{Act, Does, Key, On, add_chips};
use crate::session::Session;
use crate::settings::{Page, open_settings};
use crate::shell::{draw_zoom, words_chip};
use crate::stage::{PickedKey, Tool};
use crate::timeline::board::{Board, Lane, LaneKind};
use crate::timeline::curves::Curve;
use crate::timeline::element_rows::delete_chosen;
use crate::timeline::geometry::marks_of;
use crate::timeline::plan::{Plan, Planned, remove_knot, set_transition};
use crate::transport::Transport;

/// Shown on controls whose feature isn't in this build.
pub const LATER: &str = "Not in this build yet";

pub fn run(command: Command, models: &Models, window: &mut Window, cx: &mut App) {
    let transport = &models.transport;
    if transport.update(cx, |transport, cx| transport.take_key(command, cx)) {
        return;
    }
    match command {
        Command::Play => transport.update(cx, Transport::toggle),
        Command::Pause => transport.read(cx).pause(),
        Command::ShuttleBack => transport.update(cx, |transport, _| transport.shuttle(-1.0)),
        Command::ShuttleForward => transport.update(cx, |transport, _| transport.shuttle(1.0)),
        Command::FrameBack => models.step_frames(-1.0, cx),
        Command::FrameForward => models.step_frames(1.0, cx),
        Command::SecondBack => models.step_frames(-transport.read(cx).fps().round(), cx),
        Command::SecondForward => models.step_frames(transport.read(cx).fps().round(), cx),
        Command::ToStart => seek(models, 0.0, cx),
        Command::ToEnd => seek(models, transport.read(cx).end(), cx),
        Command::PreviousEdit => seek_edit(models, false, cx),
        Command::NextEdit => seek_edit(models, true, cx),
        Command::PreviousKey => seek_key(models, false, cx),
        Command::NextKey => seek_key(models, true, cx),
        Command::MarkIn | Command::MarkOut => mark(command == Command::MarkIn, models, cx),
        Command::Split => act(Act::Split, models, window, cx),
        Command::SplitAll => act(Act::SplitAll, models, window, cx),
        Command::Delete => delete_selected(Act::Delete, models, window, cx),
        Command::RippleDelete => delete_selected(Act::RippleDelete, models, window, cx),
        Command::Duplicate => act(Act::Duplicate, models, window, cx),
        Command::ZoomToPart => draw_zoom(models, window, cx),
        Command::AddToChat => add_to_chat(models, window, cx),
        Command::Deselect => deselect(models, cx),
        Command::ZoomIn | Command::ZoomOut => {
            let playhead = transport.read(cx).frame();
            models.stage.update(cx, |stage, cx| {
                stage.zoom_by_key(command == Command::ZoomIn, playhead, cx);
            });
        }
        Command::Fit => models.stage.update(cx, |stage, cx| stage.fit(cx)),
        Command::ToolSelect => pick(models, Tool::Select, cx),
        Command::ToolBlade => pick(models, Tool::Blade, cx),
        Command::ToolSlip => pick(models, Tool::Slip, cx),
        Command::ToolRoll => pick(models, Tool::Roll, cx),
        Command::ToolHand => pick(models, Tool::Hand, cx),
        Command::Shortcuts => open_settings(Page::Shortcuts, cx),
    }
}

/// Does an act of the menus to what is selected.
pub fn act(act: Act, models: &Models, window: &mut Window, cx: &mut App) {
    let on = On::here(models, cx);
    act.run(&on, models, window, cx);
}

/// An act of the menu bar. One with a key of its own does what the key does, and a step without any
/// says why it can't be done.
pub fn from_menu_bar(it: Act, models: &Models, window: &mut Window, cx: &mut App) {
    match it.row().key {
        Key::Of(command) => run(command, models, window, cx),
        Key::None if matches!(it.row().does, Does::Step(..)) => {
            match it.obstacle(&On::here(models, cx), models, cx) {
                Some(why) => models
                    .session
                    .update(cx, |_, cx| Session::say(why, window, cx)),
                None => act(it, models, window, cx),
            }
        }
        _ => act(it, models, window, cx),
    }
}

/// The picked words of the transcript, else what is selected.
fn add_to_chat(models: &Models, window: &mut Window, cx: &mut App) {
    let fps = models.transport.read(cx).fps();
    match models.words.read(cx).quote() {
        Some((text, from)) => add_chips(vec![words_chip(&text, from, fps)], models, cx),
        None => act(Act::AddToChat, models, window, cx),
    }
}

fn pick(models: &Models, tool: Tool, cx: &mut App) {
    models
        .stage
        .update(cx, |stage, cx| stage.pick_tool(tool, cx));
}

fn seek(models: &Models, frame: f64, cx: &mut App) {
    models
        .transport
        .update(cx, |transport, cx| transport.seek(frame, cx));
}

pub fn seek_edit(models: &Models, forwards: bool, cx: &mut App) {
    let Some(board) = models.session.read(cx).kept_board() else {
        return;
    };
    let now = models.transport.read(cx).frame();
    let edits = board.edits();
    let next = match forwards {
        true => edits.into_iter().find(|frame| *frame > now),
        false => edits.into_iter().rev().find(|frame| *frame < now),
    };
    if let Some(frame) = next {
        seek(models, frame, cx);
    }
}

fn mark(is_in: bool, models: &Models, cx: &mut App) {
    let frame = models.transport.read(cx).frame();
    models.stage.update(cx, |stage, cx| {
        let (from, to) = (stage.mark_in, stage.mark_out);
        match is_in {
            true => stage.set_marks(Some(frame), to.filter(|to| *to > frame), cx),
            false => stage.set_marks(from.filter(|from| *from < frame), Some(frame), cx),
        }
    });
}

fn edit(
    models: &Models,
    window: &mut Window,
    cx: &mut App,
    plan: impl FnOnce(&Board, &[Id], f64) -> Planned,
) {
    let frame = models.transport.read(cx).frame();
    models.session.update(cx, |session, cx| {
        let Some(board): Option<Arc<Board>> = session.kept_board() else {
            return;
        };
        let plan = plan(&board, &session.selected, frame);
        session.edit(plan, window, cx);
    });
}

/// Removes the picked key. False when there is none.
fn delete_key(models: &Models, window: &mut Window, cx: &mut App) -> bool {
    let picked = models.stage.update(cx, |stage, _| stage.picked.take());
    let Some(PickedKey { item, curve, frame }) = picked else {
        return false;
    };
    let board = models.session.read(cx).kept_board();
    let clip = board.as_ref().and_then(|board| board.clip(&item));
    let is_there = clip.is_some_and(|clip| curve.knot_at(&clip.item, frame).is_some());
    if is_there {
        edit(models, window, cx, |board, _, _| {
            remove_knot(board, &item, curve, frame)
        });
    }
    is_there
}

/// Removes the picked zoom. False when there is none.
fn delete_zoom(models: &Models, window: &mut Window, cx: &mut App) -> bool {
    let picked = models.stage.update(cx, |stage, _| stage.picked_zoom.take());
    let session = models.session.read(cx);
    let Some((item, index)) = picked.filter(|(item, _)| session.selected.contains(item)) else {
        return false;
    };
    let board = session.kept_board();
    let clip = board.as_ref().and_then(|board| board.clip(&item));
    let is_there = clip.is_some_and(|clip| {
        let zooms = board.as_ref().map(|board| board.desk().zooms(&clip.item));
        zooms.is_some_and(|zooms| index < zooms.len())
    });
    if is_there {
        edit(models, window, cx, |board, _, _| {
            board.desk().remove_zoom(&item, index).map(Plan::from)
        });
    }
    is_there
}

/// The frames of the keys of what is selected, else of every item with an open lane of keys.
fn key_frames(models: &Models, cx: &App) -> Vec<f64> {
    let session = models.session.read(cx);
    let Some(board) = session.kept_board() else {
        return Vec::new();
    };
    let stage = models.stage.read(cx);
    let is_open = |lane: &Lane| !stage.curves(lane.id()).is_empty();
    let has_open = board.clips().any(|(lane, _)| is_open(lane));
    let clips = board
        .clips()
        .filter(|(lane, clip)| match session.selected.is_empty() {
            true => !has_open || is_open(lane),
            false => session.selected.contains(&clip.item.id),
        });
    let frames = clips.flat_map(|(_, clip)| {
        let marks = marks_of(clip).into_iter();
        marks.map(|frame| clip.start + frame).collect::<Vec<_>>()
    });
    let mut frames: Vec<f64> = frames.collect();
    frames.sort_by(f64::total_cmp);
    frames
}

pub fn seek_key(models: &Models, forwards: bool, cx: &mut App) {
    let now = models.transport.read(cx).frame().floor();
    let frames = key_frames(models, cx);
    let next = match forwards {
        true => frames.into_iter().find(|frame| *frame > now),
        false => frames.into_iter().rev().find(|frame| *frame < now),
    };
    if let Some(frame) = next {
        seek(models, frame, cx);
    }
}

/// Opens the lanes of an item's keys, or closes all lanes of keys of its track.
pub fn show_keys(models: &Models, id: &str, cx: &mut App) {
    let Some(board) = models.session.read(cx).kept_board() else {
        return;
    };
    let Some((lane, clip)) = board.lane_of(id).zip(board.clip(id)) else {
        return;
    };
    let track = lane.id();
    let mut wanted = Curve::of(&clip.item);
    if wanted.is_empty() {
        wanted.push(match lane.kind {
            LaneKind::Sound => Curve::Volume,
            _ => Curve::Key(KeyProperty::Opacity),
        });
    }
    models.stage.update(cx, |stage, cx| {
        let open = stage.curves(track).to_vec();
        let shows = open.is_empty();
        for curve in if shows { wanted } else { open } {
            stage.show_curve(track, curve, shows, cx);
        }
        if shows {
            stage.reveal_curves(&board, track);
        }
    });
}

fn delete_selected(how: Act, models: &Models, window: &mut Window, cx: &mut App) {
    if delete_key(models, window, cx)
        || delete_zoom(models, window, cx)
        || delete_chosen(models, window, cx)
    {
        return;
    }
    if models.words.read(cx).has_picked() {
        models
            .words
            .update(cx, |words, cx| words.cut_picked(window, cx));
        return;
    }
    let session = models.session.read(cx);
    if let Some(cut) = session.cut.clone() {
        edit(models, window, cx, |board, _, _| {
            set_transition(board, &cut, None)
        });
    } else if session.gap.is_some() {
        act(Act::CloseGap, models, window, cx);
    } else if !session.selected.is_empty() {
        act(how, models, window, cx);
    }
}

fn deselect(models: &Models, cx: &mut App) {
    if models.words.read(cx).has_picked() {
        models.words.update(cx, |words, cx| words.clear(cx));
        return;
    }
    let stage = models.stage.read(cx);
    if stage.picked.is_some() || stage.picked_zoom.is_some() {
        models
            .stage
            .update(cx, |stage, cx| stage.pick_key(None, cx));
        return;
    }
    let picked = models.elements.read(cx).picked(models.session.read(cx));
    if let Some((item, ..)) = picked {
        models
            .elements
            .update(cx, |elements, cx| elements.choose(&item, None, cx));
        return;
    }
    models.session.update(cx, |session, cx| {
        session.set_selection(Vec::new(), cx);
    });
}

pub fn select_all(models: &Models, cx: &mut App) {
    models.session.update(cx, |session, cx| {
        let Some(board) = session.kept_board() else {
            return;
        };
        let clips = board.clips().filter(|(lane, _)| !lane.is_locked());
        let all = clips.map(|(_, clip)| clip.item.id.clone()).collect();
        session.set_selection(all, cx);
    });
}
