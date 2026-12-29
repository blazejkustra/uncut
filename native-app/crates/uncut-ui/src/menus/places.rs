//! The menus of the places around the items: tracks, empty stretches, the ruler, the picture and
//! the library.

use gpui::App;
use uncut_model::{MediaKind, SectionState, TrackKind};

use super::{Act, On, Rows, is_picture, plays_a_flow};
use crate::desk::Models;
use crate::parts::Entry;
use crate::timeline::board::Board;
use crate::timeline::markers::mark_entries;
use crate::timeline::plan::{Switch, has_own_sound, is_generated};

const NEW_TRACKS: [Act; 3] = [Act::AddVideoTrack, Act::AddTextTrack, Act::AddAudioTrack];
const RANGE: [Act; 3] = [Act::RangeToChat, Act::ExportRange, Act::ClearRange];

pub fn track_menu(on: On, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(on, models, cx) else {
        return Vec::new();
    };
    let board = rows.board.clone();
    let Some(track) = rows.on.track(&board) else {
        return Vec::new();
    };
    let is_sound = track.kind == TrackKind::Audio;
    let mut clips = track.items.iter().filter_map(|item| board.clip(&item.id));
    let is_heard = is_sound || clips.any(has_own_sound);
    rows.act(Act::TrackToChat)
        .line()
        .act(Act::RenameTrack)
        .act_if(!is_sound, Act::HideTrack)
        .act_if(is_heard, Act::MuteTrack)
        .act_if(is_heard || Switch::Solo.is_on(track), Act::SoloTrack)
        .act(Act::LockTrack)
        .line()
        .act(Act::SelectTrack)
        .beside("Add track", |rows| {
            rows.acts(&NEW_TRACKS);
        })
        .line()
        .act(Act::DeleteTrack);
    rows.done()
}

/// For an empty stretch of the lanes.
pub fn lane_menu(on: On, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(on, models, cx) else {
        return Vec::new();
    };
    let board = rows.board.clone();
    if rows.on.is_in_marks(&board) {
        rows.acts(&RANGE).line();
    }
    let (has_gap, has_track) = (rows.on.gap.is_some(), rows.on.track.is_some());
    rows.act_if(has_gap, Act::CloseGap)
        .line()
        .acts(&[Act::PlayFromHere, Act::PasteHere])
        .line()
        .acts(&[Act::Split, Act::SplitAll])
        .line()
        .act(Act::SelectAll)
        .act_if(has_track, Act::SelectTrack)
        .beside("Add track", |rows| {
            rows.acts(&NEW_TRACKS);
        });
    rows.done()
}

fn has_redo(board: &Board) -> bool {
    let mut sections = board.project.sections.iter().flatten();
    sections.any(|section| section.state == SectionState::Redo)
}

pub fn ruler_menu(on: On, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(on, models, cx) else {
        return Vec::new();
    };
    let board = rows.board.clone();
    let moment = [Act::PlayFromHere, Act::MomentToChat];
    let is_marked = rows.on.span(&board).is_some();
    let marks = mark_entries(
        models,
        rows.on.frame,
        rows.on.marked(&board).ok(),
        rows.on.at,
    );
    let is_inside = rows.on.is_in_marks(&board);
    if !is_inside {
        rows.acts(&moment).line();
    }
    if is_marked {
        rows.acts(&RANGE)
            .line()
            .acts(&[Act::LockRange, Act::LockAround, Act::RedoRange])
            .line();
    }
    if is_inside {
        rows.acts(&moment).line();
    }
    rows.entries.extend(marks);
    rows.line().act_if(has_redo(&board), Act::LockRest);
    rows.done()
}

pub fn section_menu(on: On, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(on, models, cx) else {
        return Vec::new();
    };
    let board = rows.board.clone();
    let is_redo = rows
        .on
        .section(&board)
        .is_some_and(|section| section.state == SectionState::Redo);
    rows.acts(&[Act::PlayFromHere, Act::SectionToChat])
        .line()
        .act(Act::UnmarkSection)
        .act_if(is_redo, Act::LockRest);
    rows.done()
}

pub fn note_menu(on: On, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(on, models, cx) else {
        return Vec::new();
    };
    rows.act(Act::PlayFromHere)
        .line()
        .acts(&[Act::NoteToAgent, Act::ResolveNote, Act::RemoveNote]);
    rows.done()
}

/// For an item that was pointed at in the picture.
pub fn picture_menu(on: On, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(on, models, cx) else {
        return Vec::new();
    };
    let board = rows.board.clone();
    let has_sound = rows.on.clip(&board).is_some_and(has_own_sound);
    let is_clip = rows.on.clip(&board).is_some_and(is_picture);
    rows.act(Act::AddToChat)
        .line()
        .act(Act::Split)
        .act_if(is_clip, Act::ZoomToPart)
        .act_if(has_sound, Act::DetachAudio)
        .line()
        .acts(&[Act::BringForward, Act::SendBackward, Act::ResetPosition])
        .line()
        .acts(&[Act::Copy, Act::Duplicate, Act::Delete]);
    rows.done()
}

/// For a media in the library, with what can be found out about it.
pub fn media_menu(on: On, analyses: Vec<Entry>, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(on, models, cx) else {
        return Vec::new();
    };
    let board = rows.board.clone();
    let Some(media) = rows.on.media(&board) else {
        return Vec::new();
    };
    let is_generated = is_generated(media);
    let is_seen = media.kind != MediaKind::Audio;
    let is_still = media.kind == MediaKind::Image;
    rows.act(Act::MediaToChat)
        .act_if(is_still, Act::ShowInViewer)
        .act_if(!is_still, Act::PlayInViewer)
        .line()
        .act(Act::AddMedia)
        .act_if(is_seen && !is_generated, Act::ReplaceMarked)
        .act_if(plays_a_flow(media), Act::ShootAgain);
    if is_generated {
        rows.acts(&[Act::MakeAgain, Act::EditPrompt]);
    }
    rows.line().entries.extend(analyses);
    rows.line()
        .acts(&[Act::RenameMedia, Act::ShowInFinder])
        .line()
        .act(Act::RemoveMedia);
    rows.done()
}
