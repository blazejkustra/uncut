//! The menus of the window. What an entry is called, its key, when it is off and what it does is
//! in `acts`, which the menu bar and the keys read too.

mod acts;
mod chips;
mod cuts;
mod field;
mod on;
mod places;
mod remove;
mod steps;
mod text;

use std::sync::Arc;

use gpui::{App, Pixels, Point, SharedString, Window};
use uncut_core::plan::SoundToUse;
use uncut_model::{Item as Clipped, ItemType, Media, MediaKind};

pub use self::acts::{Act, Does, Key};
pub use self::cuts::cut_menu;
pub use self::field::{ask as ask_word, ask_new as ask_name_of_new};
pub use self::on::On;
pub use self::places::{
    lane_menu, media_menu, note_menu, picture_menu, ruler_menu, section_menu, track_menu,
};
pub use self::steps::{
    Ask, Why, add_chips, ask_panel, leave_sequence, needs_film, open_library, open_panel,
    open_sequence, seek_in_film, show_media,
};
pub use self::text::{copy_text_or_clips, open_text_menu};
use crate::desk::Models;
use crate::keymap::key_for;
use crate::number;
use crate::parts::{Entry, Item, Popups};
use crate::seen::use_sound;
use crate::timeline::board::{Board, Clip, ClipKind, Lane};
use crate::timeline::plan::{Plan, Planned, SPEEDS, has_own_sound, link, replace_media, set_speed};

/// The key a menu shows for an act.
pub fn key_text(act: Act, cx: &App) -> SharedString {
    match act.row().key {
        Key::None => SharedString::default(),
        Key::Of(command) => key_for(command, cx).into(),
        Key::Menu(key) => key.into(),
    }
}

/// The entries of one menu, in groups with lines between them.
struct Rows<'a> {
    on: On,
    models: &'a Models,
    board: Arc<Board>,
    cx: &'a App,
    entries: Vec<Entry>,
}

impl<'a> Rows<'a> {
    fn new(on: On, models: &'a Models, cx: &'a App) -> Option<Self> {
        Some(Self {
            on,
            models,
            board: models.session.read(cx).kept_board()?,
            cx,
            entries: Vec::new(),
        })
    }

    fn item(&self, act: Act) -> Item {
        let (on, models) = (self.on.clone(), self.models.clone());
        let run = move |window: &mut Window, cx: &mut App| act.run(&on, &models, window, cx);
        Item::new(act.name(&self.on, &self.board), run)
            .key(key_text(act, self.cx))
            .disabled(act.obstacle(&self.on, self.models, self.cx))
    }

    fn act(&mut self, act: Act) -> &mut Self {
        let item = self.item(act);
        self.entries.push(item.into());
        self
    }

    fn acts(&mut self, acts: &[Act]) -> &mut Self {
        for act in acts {
            self.act(*act);
        }
        self
    }

    fn act_if(&mut self, shows: bool, act: Act) -> &mut Self {
        if shows {
            self.act(act);
        }
        self
    }

    /// An entry that makes one edit with a value of its own.
    fn choice(
        &mut self,
        name: impl Into<SharedString>,
        is_chosen: Option<bool>,
        plan: impl Fn(&Board) -> Planned + 'static,
    ) -> &mut Self {
        let session = self.models.session.clone();
        let mut item = Item::new(name, move |window, cx| {
            session.update(cx, |session, cx| {
                if let Some(board) = session.kept_board() {
                    session.edit(plan(&board), window, cx);
                }
            });
        });
        if let Some(is_chosen) = is_chosen {
            item = item.checked(is_chosen);
        }
        self.entries.push(item.into());
        self
    }

    fn line(&mut self) -> &mut Self {
        if !matches!(self.entries.last(), None | Some(Entry::Line)) {
            self.entries.push(Entry::Line);
        }
        self
    }

    fn rows_beside(&self, fill: impl FnOnce(&mut Self)) -> Vec<Entry> {
        let mut rows = Self {
            on: self.on.clone(),
            board: self.board.clone(),
            entries: Vec::new(),
            ..*self
        };
        fill(&mut rows);
        rows.done()
    }

    /// A menu beside this one. A single entry shows in this one instead.
    fn beside(&mut self, name: &'static str, fill: impl FnOnce(&mut Self)) -> &mut Self {
        let entries = self.rows_beside(fill);
        match entries.len() {
            0 | 1 => self.entries.extend(entries),
            _ => self.entries.push(Item::more(name, entries).into()),
        }
        self
    }

    fn done(self) -> Vec<Entry> {
        let mut entries = self.entries;
        if matches!(entries.last(), Some(Entry::Line)) {
            entries.pop();
        }
        entries
    }
}

/// The menu of what is selected, or of the empty stretch.
pub fn selection_menu(models: &Models, at: Point<Pixels>, cx: &App) -> Vec<Entry> {
    let on = On::here(models, cx).at(at);
    match on.items.is_empty() {
        true => lane_menu(on, models, cx),
        false => clip_menu(on, models, cx),
    }
}

/// The menu of the selection beside its first item, for the keyboard.
pub fn open_selection_menu(at: Point<Pixels>, models: &Models, window: &mut Window, cx: &mut App) {
    let entries = selection_menu(models, at, cx);
    Popups::menu_of("Timeline", at, entries, window, cx);
}

pub fn clip_menu(on: On, models: &Models, cx: &App) -> Vec<Entry> {
    let Some(mut rows) = Rows::new(on, models, cx) else {
        return Vec::new();
    };
    let board = rows.board.clone();
    let found = rows.on.items.first().cloned();
    let found = found.and_then(|id| Some((board.lane_of(&id)?, board.clip(&id)?)));
    let Some((lane, clip)) = found else {
        return Vec::new();
    };
    let is_one = rows.on.items.len() == 1;
    let is_captions = clip.item.item_type == ItemType::Captions;
    rows.act_if(clip.kind == ClipKind::Nested, Act::OpenSequence)
        .act(Act::AddToChat)
        .line();
    if !is_captions {
        rows.acts(&[Act::Cut, Act::Copy, Act::Paste, Act::Duplicate])
            .line();
    }
    let mut clips = rows.on.items.iter().filter_map(|id| board.clip(id));
    let has_video = clips.any(plays_video);
    rows.act(Act::Split).act_if(has_video, Act::SplitAtShots);
    if is_one {
        clip_changes(&mut rows, lane, clip);
    }
    link_acts(&mut rows, &board);
    rows.beside("Arrange", |rows| arrange_acts(rows, &board, lane, clip))
        .line();
    if is_one {
        let has_media = clip.media.is_some();
        let keys = show_keys(lane, models, cx);
        rows.beside("Show", |rows| {
            rows.act_if(has_media, Act::ShowInMedia)
                .act_if(has_media, Act::ShowInFinder)
                .act(keys);
        });
        let has_sound = has_own_sound(clip) || clip.item.item_type == ItemType::Audio;
        rows.act_if(!is_captions, Act::Rename)
            .act_if(has_sound, Act::Mute)
            .act(Act::Lock);
    }
    rows.line().acts(&[Act::Delete, Act::RippleDelete]);
    rows.done()
}

fn show_keys(lane: &Lane, models: &Models, cx: &App) -> Act {
    match models.stage.read(cx).curves(lane.id()).is_empty() {
        true => Act::ShowKeys,
        false => Act::HideKeys,
    }
}

/// Whether a device can play it once more.
fn plays_a_flow(media: &Media) -> bool {
    let source = media.source.as_ref();
    source.is_some_and(|it| {
        it.module == uncut_protocol::ARGENT_PLUGIN && it.extra.contains_key("flow")
    })
}

fn is_picture(clip: &Clip) -> bool {
    clip.item.item_type == ItemType::Clip && clip.item.media.is_some()
}

fn plays_video(clip: &Clip) -> bool {
    let media = clip.media.as_ref();
    is_picture(clip) && media.is_some_and(|media| media.kind == MediaKind::Video)
}

/// For a zoom on its clip, at the playhead.
pub fn zoom_menu(models: &Models, cx: &App) -> Vec<Entry> {
    let picked = models.stage.read(cx).picked_zoom.clone();
    let (draws, removes) = (models.clone(), models.clone());
    let draw = Item::new("Draw its part again", move |window, cx| {
        crate::shell::draw_zoom(&draws, window, cx);
    });
    let remove = Item::new("Remove the zoom", move |window, cx| {
        let Some((id, index)) = &picked else { return };
        removes.session.update(cx, |session, cx| {
            if let Some(board) = session.kept_board() {
                let plan = board.desk().remove_zoom(id, *index).map(Plan::from);
                session.edit(plan, window, cx);
            }
        });
    });
    let key = key_text(Act::Delete, cx);
    vec![
        draw.key(key_text(Act::ZoomToPart, cx)).into(),
        Entry::Line,
        remove.key(key).danger().into(),
    ]
}

fn plays_media(clip: &Clip) -> bool {
    let item = &clip.item;
    matches!(item.item_type, ItemType::Clip | ItemType::Audio) && item.media.is_some()
}

fn clip_changes(rows: &mut Rows, lane: &Lane, clip: &Clip) {
    let is_sound = clip.item.item_type == ItemType::Audio;
    if plays_media(clip) && clip.is_timed() {
        speed_menu(rows, clip);
    }
    if clip.item.item_type == ItemType::Clip && clip.is_timed() {
        past_the_end(rows, clip);
    }
    rows.act_if(is_picture(clip), Act::ZoomToPart)
        .act_if(has_own_sound(clip), Act::DetachAudio)
        .act_if(is_sound && !lane.is_main(), Act::FitToVideo);
    if plays_media(clip) {
        replace_menu(rows, clip);
        let is_flow = clip.media.as_deref().is_some_and(plays_a_flow);
        rows.act_if(is_flow, Act::ShootAgain);
    }
}

/// What a clip shows where it is longer than its footage.
fn past_the_end(rows: &mut Rows, clip: &Clip) {
    let (loops, holds) = (clip.item.loops == Some(true), clip.item.hold == Some(true));
    let entries = rows.rows_beside(|rows| {
        let id = clip.item.id.clone();
        rows.choice("Play it again", Some(loops), move |board| {
            board.desk().set_loop(&id, !loops).map(Plan::from)
        });
        let id = clip.item.id.clone();
        rows.choice("Hold the last frame", Some(holds), move |board| {
            board.desk().set_hold(&id, !holds).map(Plan::from)
        });
    });
    let why = Act::Rename.obstacle(&rows.on, rows.models, rows.cx);
    let item = Item::more("After the footage ends", entries).disabled(why);
    rows.entries.push(item.into());
}

fn speed_menu(rows: &mut Rows, clip: &Clip) {
    let (id, now) = (clip.item.id.clone(), clip.speed());
    let entries = rows.rows_beside(|rows| {
        for speed in SPEEDS {
            let id = id.clone();
            let is_now = (speed - now).abs() < 1e-6;
            rows.choice(number::speed(speed), Some(is_now), move |board| {
                set_speed(board, &id, speed)
            });
        }
        rows.act(Act::CustomSpeed).line().act(Act::KeepPitch);
    });
    let name = match number::is_other_speed(now) {
        false => "Speed".to_string(),
        true => format!("Speed, {}", number::speed(now)),
    };
    let why = Act::Rename.obstacle(&rows.on, rows.models, rows.cx);
    let item = Item::more(name, entries).disabled(why);
    rows.entries.push(item.into());
}

fn fits(item: &Clipped, media: &Media) -> bool {
    let has_sound = || {
        let probe = media.probe.as_ref();
        probe.is_some_and(|probe| probe.has_audio == Some(true))
    };
    let is_other = item.media.as_ref() != Some(&media.id);
    is_other
        && match (item.item_type, media.kind) {
            (ItemType::Audio, MediaKind::Audio) => true,
            (ItemType::Audio, MediaKind::Video) => has_sound(),
            (ItemType::Audio, _) => false,
            (_, kind) => kind != MediaKind::Audio,
        }
}

fn replace_menu(rows: &mut Rows, clip: &Clip) {
    let id = clip.item.id.clone();
    let media: Vec<_> = rows.board.project.media.to_vec();
    let entries = rows.rows_beside(|rows| {
        for media in media.iter().filter(|media| fits(&clip.item, media)) {
            let (id, with) = (id.clone(), media.id.clone());
            rows.choice(media.name.clone(), None, move |board| {
                replace_media(board, &id, &with)
            });
        }
    });
    let none = entries
        .is_empty()
        .then(|| "No other media of the project fits".into());
    let why = none.or_else(|| Act::Rename.obstacle(&rows.on, rows.models, rows.cx));
    let item = Item::more("Replace with", entries).disabled(why);
    rows.entries.push(item.into());
}

/// For items that go together, or could.
fn link_acts(rows: &mut Rows, board: &Board) {
    let desk = board.desk();
    let (items, selected) = (rows.on.items.clone(), rows.on.selected.clone());
    let is_linked = selected.iter().any(|id| desk.is_linked(id));
    let can_link = link(board, &selected).is_ok();
    let drift = items.first().and_then(|id| desk.drift(id));
    rows.act_if(is_linked, Act::Unlink)
        .act_if(can_link, Act::Link)
        .act_if(drift.is_some_and(|drift| drift != 0.0), Act::MoveIntoSync)
        .act_if(desk.can_line_up(&selected), Act::LineUpBySound);
    sound_menu(rows, &desk.sounds_to_use(&selected));
}

/// Which of the recordings of the same moment is heard.
fn sound_menu(rows: &mut Rows, sounds: &[SoundToUse]) {
    let items = rows.on.selected.clone();
    rows.beside("Use the sound of", |rows| {
        for sound in sounds {
            let models = rows.models;
            let (items, id) = (items.clone(), sound.item.clone());
            let choose = use_sound(&models.session, &models.seen, items, id);
            let item = Item::new(sound.name.clone(), move |window, cx| choose(window, cx));
            rows.entries.push(item.checked(sound.is_used).into());
        }
    });
}

fn arrange_acts(rows: &mut Rows, board: &Board, lane: &Lane, clip: &Clip) {
    let item = &clip.item;
    let is_in_group = item.group.as_ref().is_some_and(|group| !group.is_empty());
    let mut mates = board.mates(&item.id).into_iter();
    let is_under_main = mates.any(|id| board.lane_of(id).is_some_and(Lane::is_main));
    let has_picture = item.item_type != ItemType::Audio || is_in_group;
    let is_captions = item.item_type == ItemType::Captions;
    let can_go_on_main = !lane.is_main() && !is_under_main && has_picture && !is_captions;
    let is_nested = item.item_type == ItemType::Sequence;
    let is_several = rows.on.items.len() > 1;
    rows.act_if(can_go_on_main, Act::PutOnMain)
        .act_if((lane.is_main() || is_under_main) && !is_nested, Act::Nest)
        .act_if(is_nested, Act::Unnest)
        .act_if(is_in_group, Act::Ungroup)
        .act_if(is_several && !is_in_group && !lane.is_main(), Act::Group);
}

impl gpui::EventEmitter<Ask> for crate::desk::Desk {}
