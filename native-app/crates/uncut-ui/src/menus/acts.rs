//! Everything a menu can do, once: its name, its key, when it is off and what happens.

use gpui::{App, SharedString, Window};
use uncut_core::plan::{ItemSwitch, LayerStep, drift_label};
use uncut_core::review::{remove_note, resolve_note};
use uncut_model::{SectionState, TrackKind};

use super::on::On;
use super::steps::{self, Why};
use crate::clipboard::{has_items, paste_at};
use crate::commands::{run, select_all};
use crate::desk::{Models, Section};
use crate::keymap::Command;
use crate::layout::{Panel, ViewKind};
use crate::number::clock;
use crate::settings::{Page, open_settings};
use crate::timeline::board::Board;
use crate::timeline::plan::{
    Planned, Switch, add_track_beside, close_gap, delete, delete_track, detach_audio, duplicate,
    fit_to_video, flip, group, link, lock_around_stretch, lock_the_rest, mark_stretch,
    move_into_sync, move_layer, nest, place_of_added, put_on_main, reset_position, ripple_delete,
    set_keeps_pitch, split, split_all, switch_item, ungroup, unlink, unmark_stretch, unnest,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    None,
    /// The user can choose another one.
    Of(Command),
    /// It belongs to the menu bar.
    Menu(&'static str),
}

pub enum Does {
    /// One edit. It is off for the reason its plan gives.
    Edit(fn(&On, &Board) -> Planned),
    /// Anything else: why it is off, and what it does.
    Step(
        fn(&On, &Models, &App) -> Why,
        fn(&On, &Models, &mut Window, &mut App),
    ),
}

pub struct Row {
    pub name: &'static str,
    pub key: Key,
    pub does: Does,
}

macro_rules! acts {
    ($($act:ident: $name:expr, $key:expr, $does:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Act {
            $($act,)*
        }

        impl Act {
            pub const ALL: &'static [Self] = &[$(Self::$act,)*];

            pub fn row(self) -> Row {
                use Does::{Edit, Step};
                use Key::{Menu, None, Of};
                match self {
                    $(Self::$act => Row { name: $name, key: $key, does: $does },)*
                }
            }
        }
    };
}

acts! {
    AddToChat: "Add to chat", Of(Command::AddToChat), Step(steps::always, steps::add_to_chat);
    Cut: "Cut", Menu("⌘X"), Step(steps::needs_selection, steps::cut);
    Copy: "Copy", Menu("⌘C"), Step(steps::needs_selection, steps::copy);
    Paste: "Paste at the playhead", Menu("⌘V"), Step(needs_copy, |on, models, window, cx| {
        paste_at(on.playhead, models, window, cx);
    });
    PasteHere: "Paste here", None, Step(needs_copy, |on, models, window, cx| {
        paste_at(on.frame, models, window, cx);
    });
    Duplicate: "Duplicate", Of(Command::Duplicate), Edit(|on, board| duplicate(board, &on.selected));
    Split: "Split at the playhead", Of(Command::Split), Edit(|on, board| {
        split(board, &on.selected, on.playhead)
    });
    SplitAll: "Split all tracks", Of(Command::SplitAll), Edit(|on, board| split_all(board, on.playhead));
    Delete: "Delete", Of(Command::Delete), Edit(|on, board| delete(board, &on.selected, on.reach));
    RippleDelete: "Delete and close the gap", Of(Command::RippleDelete), Edit(|on, board| {
        ripple_delete(board, &on.selected, on.reach)
    });
    CloseGap: "Close gap", Of(Command::Delete), Edit(|on, board| {
        let gap = on.gap.as_ref().ok_or("There is no gap here")?;
        close_gap(board, &gap.track, &gap.next)
    });
    SelectAll: "Select all", Menu("⌘A"), Step(steps::always, |_, models, _, cx| {
        select_all(models, cx);
    });

    ZoomToPart: "Zoom to a part of the picture", Of(Command::ZoomToPart), Step(steps::can_zoom, |_, models, window, cx| {
        crate::shell::draw_zoom(models, window, cx);
    });
    SplitAtShots: "Split at shot changes", None, Step(steps::can_split_at_shots, steps::split_at_shots);
    CustomSpeed: "Custom…", None, Step(steps::always, steps::ask_speed);
    KeepPitch: "Keep pitch", None, Edit(|on, board| {
        let keeps = on.clip(board).is_some_and(|clip| clip.item.keep_pitch != Some(false));
        set_keeps_pitch(board, on.one()?, !keeps)
    });
    DetachAudio: "Detach audio", None, Edit(|on, board| {
        if on.clip(board).is_some_and(|clip| clip.item.mute == Some(true)) {
            return Err("Its sound is an item of its own or muted".to_string());
        }
        detach_audio(board, on.one()?)
    });
    FitToVideo: "Fit to video", None, Edit(|on, board| fit_to_video(board, on.one()?));
    PutOnMain: "Put on the main track", None, Edit(|on, board| put_on_main(board, on.first()?));
    Nest: "Nest", None, Edit(|on, board| nest(board, &on.items));
    OpenSequence: "Open", None, Step(steps::always, steps::open_this_sequence);
    Unnest: "Unnest", None, Edit(|on, board| unnest(board, on.one()?));
    Group: "Group", None, Edit(|on, board| group(board, &on.items));
    Ungroup: "Ungroup", None, Edit(|on, board| ungroup(board, &on.selected));
    Link: "Link", None, Edit(|on, board| link(board, &on.items));
    Unlink: "Unlink", None, Edit(|on, board| unlink(board, &on.selected));
    LineUpBySound: "Line up by sound", None, Step(steps::can_line_up, steps::line_up);
    MoveIntoSync: "Move into sync", None, Edit(|on, board| move_into_sync(board, on.first()?));
    ShowInMedia: "Show in Media", None, Step(steps::needs_media, steps::show_in_media);
    ShowInViewer: "Show in viewer", Of(Command::Play), Step(steps::needs_media, steps::open_in_viewer);
    PlayInViewer: "Play in viewer", Of(Command::Play), Step(steps::needs_media, steps::open_in_viewer);
    ShowInFinder: "Show in Finder", None, Step(steps::needs_media, steps::show_in_finder);
    ShowKeys: "Show keys", None, Step(steps::always, steps::show_keys);
    HideKeys: "Hide the keys of this track", None, Step(steps::always, steps::show_keys);
    Rename: "Rename", None, Step(steps::can_change_item, steps::rename_item);
    Mute: "Mute", None, Edit(|on, board| switch_item(board, on.one()?, ItemSwitch::Mute));
    Lock: "Lock", None, Edit(|on, board| switch_item(board, on.one()?, ItemSwitch::Locked));
    BringForward: "Bring forward", None, Edit(|on, board| {
        move_layer(board, on.one()?, LayerStep::Forward)
    });
    SendBackward: "Send backward", None, Edit(|on, board| {
        move_layer(board, on.one()?, LayerStep::Backward)
    });
    ResetPosition: "Reset position", None, Edit(|on, board| reset_position(board, on.one()?));

    RenameTrack: "Rename", None, Step(steps::can_change_track, steps::rename_track);
    HideTrack: "Hide", None, Edit(|on, board| flip(board, on.track_id()?, Switch::Hidden));
    MuteTrack: "Mute", None, Edit(|on, board| flip(board, on.track_id()?, Switch::Mute));
    SoloTrack: "Solo", None, Edit(|on, board| flip(board, on.track_id()?, Switch::Solo));
    LockTrack: "Lock", None, Edit(|on, board| flip(board, on.track_id()?, Switch::Locked));
    SelectTrack: "Select all on this track", None, Step(steps::needs_track_items, steps::select_track);
    AddVideoTrack: "Video track", None, Edit(|on, board| add_track(on, board, TrackKind::Video));
    AddTextTrack: "Text track", None, Edit(|on, board| add_track(on, board, TrackKind::Text));
    AddAudioTrack: "Audio track", None, Edit(|on, board| add_track(on, board, TrackKind::Audio));
    DeleteTrack: "Delete track", None, Edit(|on, board| delete_track(board, on.track_id()?));
    TrackToChat: "Add to chat", None, Step(steps::always, steps::track_to_chat);

    PlayFromHere: "Play from here", None, Step(steps::always, steps::play_from_here);
    MomentToChat: "Add this moment to chat", None, Step(steps::always, steps::moment_to_chat);
    RangeToChat: "Add In to Out to chat", None, Step(steps::needs_marks, steps::range_to_chat);
    ExportRange: "Export In to Out…", None, Step(steps::needs_marks, steps::export_range);
    ClearRange: "Clear In and Out", None, Step(steps::needs_any_mark, steps::clear_range);
    LockRange: "Lock In to Out", None, Edit(|on, board| {
        mark_stretch(board, on.marked(board)?, SectionState::Locked)
    });
    RedoRange: "Mark In to Out as not OK", None, Edit(|on, board| {
        mark_stretch(board, on.marked(board)?, SectionState::Redo)
    });
    LockAround: "Lock all but In to Out", None, Edit(|on, board| {
        lock_around_stretch(board, on.marked(board)?)
    });
    LockRest: "Lock the rest", None, Edit(|_, board| lock_the_rest(board));
    SectionToChat: "Add to chat", None, Step(steps::always, steps::section_to_chat);
    UnmarkSection: "Unlock", None, Edit(|on, board| {
        unmark_stretch(board, on.section.as_deref().unwrap_or_default())
    });
    ResolveNote: "Resolve", None, Edit(|on, board| {
        let id = on.note.as_deref().unwrap_or_default();
        Ok(resolve_note(id, !steps::is_resolved(board, id)).into())
    });

    NoteToAgent: "Ask the agent to address it", None, Step(steps::always, |on, models, window, cx| {
        crate::shell::ask_about_note(on.note.as_deref(), models, window, cx);
    });
    RemoveNote: "Remove", None, Edit(|on, board| {
        Ok(remove_note(&board.project, on.note.as_deref().unwrap_or_default()).into())
    });

    ShootAgain: "Shoot again", None, Step(steps::needs_media, steps::shoot_again);
    MediaToChat: "Add to chat", Of(Command::AddToChat), Step(steps::always, steps::media_to_chat);
    AddMedia: "Add to the timeline", None, Step(steps::needs_media, steps::add_media);
    ReplaceMarked: "Replace In to Out with this", None, Edit(steps::replace_marked);
    RenameMedia: "Rename", None, Step(steps::needs_media, steps::rename_media);
    RemoveMedia: "Remove from the project", Of(Command::Delete), Step(steps::needs_media, steps::remove_media);
    MakeAgain: "Make again", None, Step(steps::needs_prompt, steps::make_again);
    EditPrompt: "Edit the prompt", None, Step(steps::always, steps::edit_prompt);

    Import: "Import…", None, Step(steps::always, |_, models, window, cx| {
        steps::open_library(Section::Media, models, window, cx);
        crate::shell::choose_files(models, window, cx);
    });
    ImportLink: "Import from link…", None, Step(steps::always, |_, models, window, cx| {
        crate::shell::import_from_link(models, window, cx);
    });
    ImportNotes: "Import review notes…", None, Step(steps::always, |_, models, window, cx| {
        crate::shell::choose_notes(models, window, cx);
    });
    Export: "Export…", Menu("⌘E"), Step(steps::always, |_, models, window, cx| {
        crate::shell::export(models, window, cx);
    });
    Close: "Close project", Menu("⌘W"), Step(steps::always, steps::close);
    Library: "Library", Menu("⇧⌘L"), Step(steps::always, |_, models, window, cx| {
        steps::toggle(Panel::Library, models, window, cx);
    });
    Inspector: "Inspector", Menu("⇧⌘I"), Step(steps::always, |_, models, window, cx| {
        steps::toggle(Panel::Inspector, models, window, cx);
    });
    Chat: "Chat", Menu("⌥⌘L"), Step(steps::always, |_, models, window, cx| {
        steps::toggle(Panel::Chat, models, window, cx);
    });
    Timeline: "Timeline", Menu("⇧⌘T"), Step(steps::always, steps::toggle_timeline);
    ChatViewAndBack: "Chat view and back", Menu("⇧⌘F"), Step(steps::always, steps::chat_view_and_back);
    ChatView: "Chat view", Menu("⌥⌘1"), Step(steps::always, |_, models, window, cx| {
        steps::show_view(ViewKind::Chat, models, window, cx);
    });
    EditView: "Edit view", Menu("⌥⌘2"), Step(steps::always, |_, models, window, cx| {
        steps::show_view(ViewKind::Edit, models, window, cx);
    });
    TimelineView: "Timeline view", Menu("⌥⌘3"), Step(steps::always, |_, models, window, cx| {
        steps::show_view(ViewKind::Timeline, models, window, cx);
    });
    PictureOnly: "Picture on the whole screen", None, Step(steps::always, steps::toggle_picture);
    FullScreen: "Full screen", Menu("⌃⌘F"), Step(steps::always, |_, _, window, _| {
        window.toggle_fullscreen();
    });
    ZoomIn: "Zoom in", Of(Command::ZoomIn), Step(steps::always, |_, models, window, cx| {
        run(Command::ZoomIn, models, window, cx);
    });
    ZoomOut: "Zoom out", Of(Command::ZoomOut), Step(steps::always, |_, models, window, cx| {
        run(Command::ZoomOut, models, window, cx);
    });
    Fit: "Fit the project", Of(Command::Fit), Step(steps::always, |_, models, window, cx| {
        run(Command::Fit, models, window, cx);
    });
    Shortcuts: "Keyboard shortcuts", Of(Command::Shortcuts), Step(steps::always, |_, _, _, cx| {
        open_settings(Page::Shortcuts, cx);
    });
}

fn add_track(on: &On, board: &Board, kind: TrackKind) -> Planned {
    Ok(add_track_beside(board, kind, on.track.as_deref()))
}

fn needs_copy(_: &On, _: &Models, cx: &App) -> Why {
    (!has_items(cx)).then(|| "Copy something first".into())
}

impl Act {
    /// Its name for what it works on. The switches say what they will do.
    pub fn name(self, on: &On, board: &Board) -> SharedString {
        let count = on.items.len();
        let clip = on.clip(board);
        let track = on.track(board);
        let is_on = |switch: Switch| track.is_some_and(|track| switch.is_on(track));
        let is_locked = clip.is_some_and(|clip| clip.is_locked());
        let is_muted = clip.is_some_and(|clip| clip.item.mute == Some(true));
        let name = match self {
            Self::AddToChat if count > 1 => return format!("Add {count} items to chat").into(),
            Self::Delete if count > 1 => return format!("Delete {count} items").into(),
            Self::Group => return format!("Group {count} items").into(),
            Self::Link => return format!("Link {} items", on.selected.len()).into(),
            Self::MoveIntoSync => {
                let drift = on.items.first().and_then(|id| board.desk().drift(id));
                let drift = drift.map(drift_label).unwrap_or_default();
                return format!("Move into sync ({drift})").into();
            }
            Self::DetachAudio if is_muted => "Audio detached",
            Self::Mute if is_muted => "Unmute",
            Self::Lock if is_locked => "Unlock",
            Self::HideTrack if is_on(Switch::Hidden) => "Show",
            Self::MuteTrack if is_on(Switch::Mute) => "Unmute",
            Self::SoloTrack if is_on(Switch::Solo) => "End solo",
            Self::LockTrack if is_on(Switch::Locked) => "Unlock",
            Self::UnmarkSection => match on.section(board).map(|it| it.state) {
                Some(SectionState::Redo) => "Mark as OK",
                _ => "Unlock",
            },
            Self::ResolveNote if steps::is_resolved(board, on.note.as_deref().unwrap_or("")) => {
                "Reopen"
            }
            Self::ReplaceMarked => match on.skimmed.filter(|frame| *frame > 0.0) {
                Some(frame) => {
                    let from = clock(frame / board.fps);
                    return format!("Replace In to Out with this, from {from}").into();
                }
                None => self.row().name,
            },
            Self::AddMedia => {
                let place = on.media(board).map(|media| place_of_added(media));
                return format!("Add {}", place.unwrap_or("to the timeline")).into();
            }
            _ => self.row().name,
        };
        name.into()
    }

    /// Why it can't be done now.
    pub fn obstacle(self, on: &On, models: &Models, cx: &App) -> Why {
        let session = models.session.read(cx);
        match self.row().does {
            Does::Step(obstacle, _) => obstacle(on, models, cx),
            Does::Edit(plan) => {
                let board = session.kept_board()?;
                let made = plan(on, &board).and_then(|plan| match plan.ops.is_empty() {
                    true => Ok(()),
                    false => board.desk().draft(&plan.ops).map(drop),
                });
                made.err().map(Into::into)
            }
        }
    }

    pub fn run(self, on: &On, models: &Models, window: &mut Window, cx: &mut App) {
        match self.row().does {
            Does::Step(_, step) => step(on, models, window, cx),
            Does::Edit(plan) => models.session.update(cx, |session, cx| {
                if let Some(board) = session.kept_board() {
                    session.edit(plan(on, &board), window, cx);
                }
            }),
        }
    }
}
