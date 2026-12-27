//! What the keys, the menus and the buttons do.

use std::sync::Arc;

use gpui::{App, SharedString, Window};
use uncut_core::keys::KeyProperty;
use uncut_core::plan::drift_label;
use uncut_model::Id;

use crate::clipboard::{
    copy_selected, cut_selected, duplicate_selected, has_items, paste_at_playhead,
};
use crate::desk::Models;
use crate::keymap::{Command, key_for};
use crate::parts::{Entry, Item};
use crate::settings::{Page, open_settings};
use crate::stage::{PickedKey, Tool};
use crate::timeline::board::{Board, LaneKind};
use crate::timeline::curves::Curve;
use crate::timeline::geometry::marks_of;
use crate::timeline::plan::{
    Planned, close_gap, delete, detach_audio, has_own_sound, link, move_into_sync, remove_knot,
    ripple_delete, split, split_all, unlink,
};

/// Shown on controls whose feature isn't in this build.
pub const LATER: &str = "Not in this build yet";

pub fn run(command: Command, models: &Models, window: &mut Window, cx: &mut App) {
    let transport = &models.transport;
    match command {
        Command::Play => transport.read(cx).toggle(),
        Command::Pause => transport.read(cx).pause(),
        Command::ShuttleBack => transport.read(cx).shuttle(-1.0),
        Command::ShuttleForward => transport.read(cx).shuttle(1.0),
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
        Command::Split => edit(models, window, cx, |board, selected, frame| {
            split(board, selected, frame)
        }),
        Command::SplitAll => edit(models, window, cx, |board, _, frame| {
            split_all(board, frame)
        }),
        Command::Delete => delete_selected(models, false, window, cx),
        Command::RippleDelete => delete_selected(models, true, window, cx),
        Command::Duplicate => duplicate_selected(models, window, cx),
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

/// The frames of the keys of what is selected, else of every item with an open lane of keys.
fn key_frames(models: &Models, cx: &App) -> Vec<f64> {
    let session = models.session.read(cx);
    let Some(board) = session.kept_board() else {
        return Vec::new();
    };
    let stage = models.stage.read(cx);
    let clips = board
        .clips()
        .filter(|(lane, clip)| match session.selected.is_empty() {
            true => !stage.curves(lane.id()).is_empty(),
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
fn show_keys(models: &Models, id: &str, cx: &mut App) {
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

fn delete_selected(models: &Models, ripples: bool, window: &mut Window, cx: &mut App) {
    if delete_key(models, window, cx) {
        return;
    }
    if models.words.read(cx).has_picked() {
        models
            .words
            .update(cx, |words, cx| words.cut_picked(window, cx));
        return;
    }
    if let Some(gap) = models.session.read(cx).gap.clone() {
        edit(models, window, cx, |board, _, _| {
            close_gap(board, &gap.track, &gap.next)
        });
        return;
    }
    if models.session.read(cx).selected.is_empty() {
        return;
    }
    edit(models, window, cx, |board, selected, _| match ripples {
        true => ripple_delete(board, selected),
        false => delete(board, selected),
    });
}

fn deselect(models: &Models, cx: &mut App) {
    if models.words.read(cx).has_picked() {
        models.words.update(cx, |words, cx| words.clear(cx));
        return;
    }
    if models.stage.read(cx).picked.is_some() {
        models
            .stage
            .update(cx, |stage, cx| stage.pick_key(None, cx));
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

/// For items that go together, or could.
fn link_rows(models: &Models, cx: &App) -> Vec<Entry> {
    let session = models.session.read(cx);
    let Some(board) = session.kept_board() else {
        return Vec::new();
    };
    let row = |name: String, plan: fn(&Board, &[Id]) -> Planned| -> Entry {
        let models = models.clone();
        Item::new(name, move |window, cx| {
            edit(&models, window, cx, |board, selected, _| {
                plan(board, selected)
            });
        })
        .into()
    };
    let selected = &session.selected;
    let desk = board.desk();
    let mut rows = Vec::new();
    if selected.iter().any(|id| desk.is_linked(id)) {
        rows.push(row("Unlink".to_string(), unlink));
    }
    if link(&board, selected).is_ok() {
        rows.push(row(format!("Link {} items", selected.len()), link));
    }
    let drift = selected.first().and_then(|id| desk.drift(id));
    if let Some(drift) = drift.filter(|drift| *drift != 0.0) {
        let name = format!("Move into sync ({})", drift_label(drift));
        rows.push(row(name, |board, selected| {
            let first = selected.first().ok_or("Select something first")?;
            move_into_sync(board, first)
        }));
    }
    if !rows.is_empty() {
        rows.push(Entry::Line);
    }
    rows
}

/// For one clip of a video with sound.
fn detach_row(models: &Models, cx: &App) -> Option<Entry> {
    let session = models.session.read(cx);
    let board = session.kept_board()?;
    let id = session.selected.first()?.clone();
    let clip = board.clip(&id).filter(|clip| has_own_sound(clip))?;
    let is_alone = board.with_mates(&id).len() >= session.selected.len();
    let is_detached = clip.item.mute == Some(true);
    let name = match is_detached {
        true => "Audio detached",
        false => "Detach audio",
    };
    let reason = match () {
        () if is_detached => Some("Its sound is an item of its own or muted".into()),
        () if !is_alone => Some("Select one clip".into()),
        () => board.find(&id).and_then(|at| board.lock_of(at)),
    };
    let models = models.clone();
    let run = move |window: &mut Window, cx: &mut App| {
        edit(&models, window, cx, |board, _, _| detach_audio(board, &id));
    };
    Some(Item::new(name, run).disabled(reason).into())
}

/// What a right-click on the lanes offers for the selection.
pub fn timeline_menu(models: &Models, cx: &App) -> Vec<Entry> {
    let session = models.session.read(cx);
    let item = |name: &'static str, command: Command, reason: Option<&'static str>| -> Entry {
        let models = models.clone();
        Item::new(name, move |window, cx| run(command, &models, window, cx))
            .key(SharedString::from(key_for(command, cx)))
            .disabled(reason)
            .into()
    };
    if session.gap.is_some() {
        return vec![item("Close gap", Command::Delete, None)];
    }
    let nothing = session
        .selected
        .is_empty()
        .then_some("Select something first");
    let empty = (!has_items(cx)).then_some("Copy something first");
    let one = match session.selected.as_slice() {
        [first, ..] => Some(first.clone()),
        [] => None,
    };
    let has_lanes = one.as_ref().is_some_and(|id| {
        let board = session.kept_board();
        let lane = board.as_ref().and_then(|board| board.lane_of(id));
        lane.is_some_and(|lane| !models.stage.read(cx).curves(lane.id()).is_empty())
    });
    let keys = match has_lanes {
        true => "Hide the keys of this track",
        false => "Show keys",
    };
    let keyed = models.clone();
    let (all, cuts, copies, pastes) = (
        models.clone(),
        models.clone(),
        models.clone(),
        models.clone(),
    );
    let mut entries = vec![
        Item::new("Cut", move |window, cx| cut_selected(&cuts, window, cx))
            .key("⌘X")
            .disabled(nothing)
            .into(),
        Item::new("Copy", move |_, cx| {
            copy_selected(&copies, cx);
        })
        .key("⌘C")
        .disabled(nothing)
        .into(),
        Item::new("Paste at the playhead", move |window, cx| {
            paste_at_playhead(&pastes, window, cx);
        })
        .key("⌘V")
        .disabled(empty)
        .into(),
        item("Duplicate", Command::Duplicate, nothing),
        Entry::Line,
        item("Split at the playhead", Command::Split, None),
        item("Split all tracks", Command::SplitAll, None),
        Item::new(keys, move |_, cx| {
            if let Some(id) = &one {
                show_keys(&keyed, id, cx);
            }
        })
        .disabled(nothing)
        .into(),
        Entry::Line,
    ];
    entries.extend(detach_row(models, cx));
    entries.extend(link_rows(models, cx));
    entries.extend([
        item("Delete", Command::Delete, nothing),
        item("Ripple delete", Command::RippleDelete, nothing),
        Entry::Line,
        Item::new("Select all", move |_, cx| select_all(&all, cx))
            .key("⌘A")
            .into(),
    ]);
    entries
}
