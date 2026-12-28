//! What the menus do besides one edit.

use std::path::Path;

use gpui::{App, SharedString, Window};
use uncut_core::plan::Look;
use uncut_model::{Id, MediaKind};
use uncut_protocol::GenerateRequest;

use super::chips::{media_chip, range_chip, track_chip};
use super::field::ask;
use super::on::On;
use crate::agent::Chip;
use crate::clipboard::{copy_selected, cut_selected};
use crate::commands;
use crate::desk::{Models, Section};
use crate::layout::{Panel, ViewKind};
use crate::leaving::leave_project;
use crate::number::typed;
use crate::parts::Popups;
use crate::shell::{draft_of, export_marked, item_chip, moment_chip};
use crate::timeline::board::{Board, locked_lane};
use crate::timeline::plan::{
    Planned, clip_to_zoom, rename_item as with_name, rename_media as with_media_name,
    replace_marked as in_marks, set_speed,
};
use crate::values::leader;

/// Shows the timeline of a sequence in place of the one that plays it.
pub fn open_sequence(models: &Models, item: &str, cx: &mut App) {
    let frame = models.transport.read(cx).frame();
    models
        .session
        .update(cx, |session, cx| session.enter(item, frame, cx));
}

/// Goes back from a sequence to the timeline that plays it.
pub fn leave_sequence(models: &Models, cx: &mut App) {
    let frame = models.transport.read(cx).frame();
    models
        .session
        .update(cx, |session, cx| session.leave(frame, cx));
}

/// Puts the playhead on a frame of the film, out of a sequence that is opened.
pub fn seek_in_film(models: &Models, frame: f64, cx: &mut App) {
    let was_inside = models
        .session
        .update(cx, |session, cx| session.back_to_film(frame, cx));
    if !was_inside {
        models
            .transport
            .update(cx, |transport, cx| transport.seek(frame, cx));
    }
}

pub fn open_this_sequence(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    if let Ok(id) = on.one() {
        open_sequence(models, id, cx);
    }
}

/// Why something is off, or nothing.
pub type Why = Option<SharedString>;

pub fn can_zoom(on: &On, models: &Models, cx: &App) -> Why {
    let board = models.session.read(cx).kept_board()?;
    let clip = clip_to_zoom(&board, &on.selected, on.playhead);
    clip.err().map(Into::into)
}

/// What looks at footage first knows only the film itself.
pub fn needs_film(models: &Models, cx: &App) -> Why {
    let is_inside = !models.session.read(cx).opened_ones().is_empty();
    let why = "Close the sequence first: this works on clips of the film itself";
    is_inside.then(|| why.into())
}

pub fn can_split_at_shots(on: &On, models: &Models, cx: &App) -> Why {
    if let Some(why) = needs_film(models, cx) {
        return Some(why);
    }
    let board = models.session.read(cx).kept_board()?;
    let look = Look::SplitAtShots(on.selected.clone());
    board.desk().to_see(&look).err().map(Into::into)
}

/// The selected items, first the one that the Inspector shows how far it is for.
fn led(on: &On, models: &Models, cx: &App) -> Vec<Id> {
    let mut items = on.selected.clone();
    let board = models.session.read(cx).kept_board();
    let lead = board.and_then(|board| Some(leader(&board, &items)?.id().to_owned()));
    if let Some(at) = items.iter().position(|id| Some(id) == lead.as_ref()) {
        items.swap(0, at);
    }
    items
}

pub fn split_at_shots(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let clips = led(on, models, cx);
    models
        .seen
        .update(cx, |seen, cx| seen.split_at_shots(clips, window, cx));
}

pub fn line_up(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let items = led(on, models, cx);
    models
        .seen
        .update(cx, |seen, cx| seen.line_up(items, None, window, cx));
}

pub fn can_line_up(on: &On, models: &Models, cx: &App) -> Why {
    if let Some(why) = needs_film(models, cx) {
        return Some(why);
    }
    let board = models.session.read(cx).kept_board()?;
    let why = board.desk().sounds_to_hear(&on.selected).err();
    why.map(Into::into)
}

/// Something a panel of the window does for a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// The message field has the keyboard, in a chat that shows.
    WriteMessage,
    /// The chat of an agent shows the turn it does now.
    ShowWork(Id),
    /// The Inspector shows what is selected, or what the checks found.
    Inspect { shows_checks: bool },
    /// The Inspector shows, with the first words of the component ready to be typed over.
    WriteComponent(Id),
    /// The Inspector shows, with the translated card at the playhead ready to be typed over.
    WriteTranslation,
    /// What it is drawn with changed, and the project didn't.
    DrawPicture,
    /// The track's name is typed in its head.
    RenameTrack(Id),
    /// The media is chosen and in sight in the library.
    ShowMedia(Id),
    /// The generator starts on another one.
    MakeAgain(Box<GenerateRequest>),
    /// The form of the generator is filled in.
    EditPrompt(Box<GenerateRequest>),
}

pub fn ask_panel(what: Ask, models: &Models, cx: &mut App) {
    models.desk.update(cx, |_, cx| cx.emit(what));
}

fn board(models: &Models, cx: &App) -> Option<std::sync::Arc<Board>> {
    models.session.read(cx).kept_board()
}

pub fn always(_: &On, _: &Models, _: &App) -> Why {
    None
}

pub fn needs_selection(on: &On, _: &Models, _: &App) -> Why {
    on.selected
        .is_empty()
        .then(|| "Select something first".into())
}

pub fn needs_media(on: &On, models: &Models, cx: &App) -> Why {
    let board = board(models, cx)?;
    let is_there = on.media(&board).is_some();
    (!is_there).then(|| "Its media isn't in the project any more".into())
}

pub fn can_change_item(on: &On, models: &Models, cx: &App) -> Why {
    let board = board(models, cx)?;
    let id = match on.one() {
        Ok(id) => id,
        Err(why) => return Some(why.into()),
    };
    board.lock_of(board.find(id)?).map(Into::into)
}

pub fn can_change_track(on: &On, models: &Models, cx: &App) -> Why {
    let board = board(models, cx)?;
    let mut lanes = board.lanes.iter();
    let lane = lanes.find(|lane| Some(&lane.track.id) == on.track.as_ref())?;
    lane.is_locked().then(|| locked_lane(lane).into())
}

pub fn needs_track_items(on: &On, models: &Models, cx: &App) -> Why {
    let board = board(models, cx)?;
    let track = on.track(&board)?;
    track.items.is_empty().then(|| "The track is empty".into())
}

pub fn needs_marks(on: &On, models: &Models, cx: &App) -> Why {
    let board = board(models, cx)?;
    on.marked(&board).err().map(Into::into)
}

pub fn needs_any_mark(on: &On, _: &Models, _: &App) -> Why {
    let has_none = on.marks == (None, None);
    has_none.then(|| "Nothing is marked".into())
}

/// Points the next message at these.
pub fn add_chips(chips: Vec<Chip>, models: &Models, cx: &mut App) {
    models.talk.update(cx, |talk, cx| {
        for chip in chips {
            talk.add_chip(chip, cx);
        }
    });
    ask_panel(Ask::WriteMessage, models, cx);
}

/// The items, or the moment when nothing is selected.
pub fn add_to_chat(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    let Some(board) = board(models, cx) else {
        return;
    };
    let clips = on.items.iter().filter_map(|id| board.clip(id));
    let mut chips: Vec<Chip> = clips.map(|clip| item_chip(clip, board.fps)).collect();
    if chips.is_empty() {
        chips.push(moment_chip(on.frame, board.fps));
    }
    add_chips(chips, models, cx);
}

pub fn track_to_chat(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let chip = board.and_then(|board| on.track(&board).map(track_chip));
    add_chips(chip.into_iter().collect(), models, cx);
}

pub fn media_to_chat(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let chip = board.and_then(|board| on.media(&board).map(|media| media_chip(media)));
    add_chips(chip.into_iter().collect(), models, cx);
}

pub fn moment_to_chat(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    let fps = models.transport.read(cx).fps();
    add_chips(vec![moment_chip(on.frame, fps)], models, cx);
}

pub fn range_to_chat(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let chip = board.and_then(|board| Some(range_chip(on.marked(&board).ok()?, board.fps)));
    add_chips(chip.into_iter().collect(), models, cx);
}

pub fn section_to_chat(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let chip = board.and_then(|board| {
        let section = on.section(&board)?;
        Some(range_chip((section.start, section.end), board.fps))
    });
    add_chips(chip.into_iter().collect(), models, cx);
}

pub fn cut(_: &On, models: &Models, window: &mut Window, cx: &mut App) {
    cut_selected(models, window, cx);
}

pub fn copy(_: &On, models: &Models, window: &mut Window, cx: &mut App) {
    copy_selected(models, window, cx);
}

pub fn show_keys(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    if let Ok(id) = on.first() {
        commands::show_keys(models, id, cx);
    }
}

pub fn open_library(section: Section, models: &Models, window: &mut Window, cx: &mut App) {
    models
        .desk
        .update(cx, |desk, cx| desk.open_section(section, cx));
    open_panel(Panel::Library, models, window, cx);
}

pub fn open_panel(panel: Panel, models: &Models, window: &mut Window, cx: &mut App) {
    let still = models.is_still(cx);
    models.desk.update(cx, |desk, cx| {
        if !desk.is_open(panel, window) {
            desk.toggle(panel, still, window, cx);
        }
    });
}

pub fn show_in_media(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let id = board.and_then(|board| Some(on.media(&board)?.id.clone()));
    if let Some(id) = id {
        show_media(id, models, window, cx);
    }
}

pub fn show_media(id: Id, models: &Models, window: &mut Window, cx: &mut App) {
    open_library(Section::Media, models, window, cx);
    ask_panel(Ask::ShowMedia(id), models, cx);
}

pub fn shoot_again(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let media = board.as_ref().and_then(|board| on.media(board));
    if let Some(media) = media {
        crate::shell::record::shoot_again(media, models, window, cx);
    }
}

fn draft(on: &On, models: &Models, cx: &App) -> Option<Box<GenerateRequest>> {
    let board = board(models, cx)?;
    draft_of(on.media(&board)?).map(Box::new)
}

pub fn needs_prompt(on: &On, models: &Models, cx: &App) -> Why {
    let draft = draft(on, models, cx);
    let has_none = draft.is_none_or(|draft| draft.prompt.is_empty());
    has_none.then(|| "Its prompt wasn't saved".into())
}

pub fn make_again(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    if let Some(draft) = draft(on, models, cx) {
        open_library(Section::Generate, models, window, cx);
        ask_panel(Ask::MakeAgain(draft), models, cx);
    }
}

pub fn edit_prompt(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    if let Some(draft) = draft(on, models, cx) {
        open_library(Section::Generate, models, window, cx);
        ask_panel(Ask::EditPrompt(draft), models, cx);
    }
}

pub fn open_in_viewer(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    let Some(board) = board(models, cx) else {
        return;
    };
    if let Some(media) = on.media(&board) {
        let plays = media.kind != MediaKind::Image;
        let transport = models.transport.clone();
        transport.update(cx, |transport, cx| transport.open_source(media, plays, cx));
    }
}

pub fn show_in_finder(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let session = models.session.read(cx);
    let Some(open) = session.open() else { return };
    let Some(media) = on.media(open.board()) else {
        return;
    };
    let path = Path::new(&open.snapshot.dir).join(&media.path);
    crate::away::reveal(&path, window, cx);
}

/// Asks for a word beside the pointer, and makes an edit of it.
fn ask_for(
    label: &'static str,
    now: String,
    on: &On,
    models: &Models,
    plan: impl Fn(&Board, &str) -> Planned + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let session = models.session.clone();
    let done = move |text: &str, window: &mut Window, cx: &mut App| {
        session.update(cx, |session, cx| {
            if let Some(board) = session.kept_board() {
                session.edit(plan(&board, text), window, cx);
            }
        });
    };
    ask(label, now, on.at, done, window, cx);
}

pub fn rename_item(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let clip = board.as_ref().and_then(|board| on.clip(board));
    let Some(clip) = clip else { return };
    let (id, name) = (clip.item.id.clone(), clip.name.to_string());
    let plan = move |board: &Board, text: &str| with_name(board, &id, text);
    ask_for("Name", name, on, models, plan, window, cx);
}

pub fn rename_media(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let media = board.as_ref().and_then(|board| on.media(board));
    let Some(media) = media else { return };
    let (id, name) = (media.id.clone(), media.name.clone());
    let plan = move |board: &Board, text: &str| Ok(with_media_name(board, &id, text));
    ask_for("Name", name, on, models, plan, window, cx);
}

pub fn ask_speed(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let board = board(models, cx);
    let clip = board.as_ref().and_then(|board| on.clip(board));
    let Some(clip) = clip else { return };
    let (id, now) = (clip.item.id.clone(), clip.speed());
    let plan = move |board: &Board, text: &str| {
        let times = typed(text, now).ok_or("Type a speed such as 1.5×")?;
        let part = if text.contains('%') { 0.01 } else { 1.0 };
        set_speed(board, &id, times * part)
    };
    let shown = crate::number::speed(now);
    ask_for("Speed", shown, on, models, plan, window, cx);
}

pub fn rename_track(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    if let Some(track) = on.track.clone() {
        ask_panel(Ask::RenameTrack(track), models, cx);
    }
}

pub fn select_track(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    models.session.update(cx, |session, cx| {
        let board = session.kept_board();
        let track = board.as_ref().and_then(|board| on.track(board));
        let ids = track.into_iter().flat_map(|track| &track.items);
        let ids = ids.map(|item| item.id.clone()).collect();
        session.set_selection(ids, cx);
    });
}

pub fn play_from_here(on: &On, models: &Models, _: &mut Window, cx: &mut App) {
    models.transport.update(cx, |transport, cx| {
        transport.seek(on.frame, cx);
        if !transport.is_playing() {
            transport.toggle(cx);
        }
    });
}

pub fn export_range(_: &On, models: &Models, window: &mut Window, cx: &mut App) {
    export_marked(models, window, cx);
}

pub fn clear_range(_: &On, models: &Models, _: &mut Window, cx: &mut App) {
    models
        .stage
        .update(cx, |stage, cx| stage.set_marks(None, None, cx));
}

pub fn is_resolved(board: &Board, note: &str) -> bool {
    let mut notes = board.project.review_notes.iter().flatten();
    notes.any(|it| it.id == note && it.resolved == Some(true))
}

pub fn add_media(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let Some(board) = board(models, cx) else {
        return;
    };
    if let Some(media) = on.media(&board) {
        crate::shell::add_to_timeline(models, media, window, cx);
    }
}

pub fn replace_marked(on: &On, board: &Board) -> Planned {
    let media = on.media.as_deref().unwrap_or_default();
    let from = on.skimmed.unwrap_or(0.0);
    let selected = on.items.first().map(String::as_str);
    in_marks(board, (media, from), on.marks, selected)
}

pub fn remove_media(on: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let Some(id) = on.media.clone() else { return };
    super::remove::ask(models, &id, window, cx);
}

pub fn toggle(panel: Panel, models: &Models, window: &mut Window, cx: &mut App) {
    let still = models.is_still(cx);
    models
        .desk
        .update(cx, |desk, cx| desk.toggle(panel, still, window, cx));
}

pub fn toggle_timeline(_: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let still = models.is_still(cx);
    models
        .desk
        .update(cx, |desk, cx| desk.toggle_timeline(still, window, cx));
}

pub fn chat_view_and_back(_: &On, models: &Models, window: &mut Window, cx: &mut App) {
    let still = models.is_still(cx);
    models
        .desk
        .update(cx, |desk, cx| desk.toggle_chat_view(still, window, cx));
}

pub fn show_view(view: ViewKind, models: &Models, window: &mut Window, cx: &mut App) {
    let still = models.is_still(cx);
    models
        .desk
        .update(cx, |desk, cx| desk.show(view, still, window, cx));
}

pub fn toggle_picture(_: &On, models: &Models, window: &mut Window, cx: &mut App) {
    models.desk.update(cx, |desk, cx| {
        let shows = !desk.is_full();
        desk.show_full(shows, window, cx);
    });
}

/// The sheet in front, else the project, else the window.
pub fn close(_: &On, models: &Models, window: &mut Window, cx: &mut App) {
    if models.popups.read(cx).has_sheet() {
        Popups::close_sheet(window, cx);
    } else if models.session.read(cx).open().is_some() {
        leave_project(models, window, cx);
    } else {
        window.remove_window();
    }
}
