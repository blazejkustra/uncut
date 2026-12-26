//! What the keys, the menus and the buttons do.

use std::sync::Arc;

use gpui::{App, SharedString, Window};
use uncut_model::Id;

use crate::clipboard::{
    copy_selected, cut_selected, duplicate_selected, has_items, paste_at_playhead,
};
use crate::desk::Models;
use crate::keymap::{Command, keymap};
use crate::parts::{Entry, Item};
use crate::stage::Tool;
use crate::timeline::board::Board;
use crate::timeline::plan::{Planned, close_gap, delete, ripple_delete, split, split_all};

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
        Command::ToolHand => pick(models, Tool::Hand, cx),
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

fn delete_selected(models: &Models, ripples: bool, window: &mut Window, cx: &mut App) {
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

/// What a right-click on the lanes offers for the selection.
pub fn timeline_menu(models: &Models, cx: &App) -> Vec<Entry> {
    let session = models.session.read(cx);
    let keymap = keymap(cx);
    let item = |name: &'static str, command: Command, reason: Option<&'static str>| -> Entry {
        let models = models.clone();
        Item::new(name, move |window, cx| run(command, &models, window, cx))
            .key(SharedString::from(keymap.key(command).to_string()))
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
    let (all, cuts, copies, pastes) = (
        models.clone(),
        models.clone(),
        models.clone(),
        models.clone(),
    );
    vec![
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
        Entry::Line,
        item("Delete", Command::Delete, nothing),
        item("Ripple delete", Command::RippleDelete, nothing),
        Entry::Line,
        Item::new("Select all", move |_, cx| select_all(&all, cx))
            .key("⌘A")
            .into(),
    ]
}
