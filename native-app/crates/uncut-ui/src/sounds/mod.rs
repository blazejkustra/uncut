//! The library of sounds: what is searched where, what came back, and the sound that is on its way
//! into the project.

mod entry;
mod listening;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, Context, Entity, SharedString, Task, Window};
use jiff::Timestamp;
use uncut_core::library::{EFFECT_CATEGORIES, MUSIC_GENRES, QuickSearch, limit_sentence};
use uncut_core::plan::LibrarySound;
use uncut_protocol::{
    AddedSound, Client, FolderAt, LibraryAdd, LibraryFind, LibraryFolderAdd, LibraryFolderRemove,
    LibraryFolders, LibraryKind, LibraryLimit, LibraryResult, LibrarySearch, LibrarySource,
    LibraryStateNow, LimitScope, Nothing, Refusal, SoundFolder, SoundFoldersAsked, WhichFolder,
    WhichSound, call,
};

pub use self::entry::{Sound, licence_name};
pub use self::listening::{Heard, Listening, Outline};
use crate::preferences::{prefer, preferences};
use crate::session::{Session, Switched};
use crate::timeline::board::Board;
use crate::timeline::plan::{Drop, Planned, Snap, add_sound, drop_sound};
use crate::transport::Transport;

/// Lists the songs of the Music app as a folder.
const MUSIC_APP: &str = "@music";
/// A kind of effect that only the sounds of Uncut have.
const ONLY_BUNDLED: &str = "meme";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// The effects that come with Uncut.
    Pack,
    Folders,
    MusicApp,
    Online(LibrarySource),
}

const OPENVERSE: Source = Source::Online(LibrarySource::Openverse);
const FREESOUND: Source = Source::Online(LibrarySource::Freesound);

impl Source {
    pub fn all(kind: LibraryKind) -> [Self; 4] {
        match kind {
            LibraryKind::Music => [Self::Folders, Self::MusicApp, OPENVERSE, FREESOUND],
            LibraryKind::Sfx => [Self::Pack, OPENVERSE, FREESOUND, Self::Folders],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Pack => "Uncut sounds",
            Self::Folders => "Your folders",
            Self::MusicApp => "Music library",
            Self::Online(LibrarySource::Openverse) => "Openverse",
            Self::Online(LibrarySource::Freesound) => "Freesound",
        }
    }

    fn kept_as(self) -> &'static str {
        match self {
            Self::Pack => "pack",
            Self::Folders => "folders",
            Self::MusicApp => "music-app",
            Self::Online(source) => wire_name(source),
        }
    }

    fn first(kind: LibraryKind) -> Self {
        match kind {
            LibraryKind::Music => OPENVERSE,
            LibraryKind::Sfx => Self::Pack,
        }
    }

    /// Whether its sounds have a mood or a kind to choose.
    pub fn has_moods(self) -> bool {
        matches!(self, Self::Pack | Self::Online(_))
    }
}

pub fn wire_name(source: LibrarySource) -> &'static str {
    match source {
        LibrarySource::Openverse => "openverse",
        LibrarySource::Freesound => "freesound",
    }
}

fn place_of(kind: LibraryKind) -> usize {
    match kind {
        LibraryKind::Music => 0,
        LibraryKind::Sfx => 1,
    }
}

/// What an online source answered.
pub struct Found {
    /// What was asked for.
    pub words: String,
    result: LibraryResult,
    pub sounds: Vec<Sound>,
}

impl Found {
    fn new(words: String, result: LibraryResult) -> Self {
        let sounds = result.hits.iter().map(Sound::from).collect();
        Self {
            words,
            result,
            sounds,
        }
    }

    pub fn has_more(&self) -> bool {
        self.result.limit.is_none() && self.result.page < self.result.pages
    }

    /// What was searched for in place of the words, and why.
    pub fn instead(&self) -> Option<String> {
        let searched = self.result.searched.as_ref();
        let words = &self.words;
        match (&self.result.note, searched) {
            (Some(note), Some(searched)) => Some(format!("{note} Searched for \"{searched}\".")),
            (Some(note), None) => Some(note.clone()),
            (None, Some(searched)) => Some(format!(
                "Nothing for \"{words}\", so this searched for \"{searched}\"."
            )),
            (None, None) => None,
        }
    }

    pub fn limit(&self) -> Option<(SharedString, f64)> {
        let limit = self.result.limit.as_ref()?;
        let left = milliseconds_until(limit);
        let name = Source::Online(self.result.source).name();
        let sentence = limit_sentence(name, limit.scope == LimitScope::Day, left);
        Some((sentence.into(), left))
    }
}

fn milliseconds_until(limit: &LibraryLimit) -> f64 {
    let until = limit.until.parse::<Timestamp>();
    until.map_or(0.0, |until| {
        (until.as_millisecond() - Timestamp::now().as_millisecond()) as f64
    })
}

/// Music and effects are looked for apart: each keeps where and for what.
struct Shelf {
    source: Source,
    mood: Option<&'static QuickSearch>,
    found: Option<Found>,
    problem: Option<SharedString>,
    is_busy: bool,
    /// Counts up with each search. An answer to an older one is dropped.
    turn: u64,
}

impl Shelf {
    fn new(kind: LibraryKind, kept: Option<&String>) -> Self {
        let kept = kept.and_then(|kept| {
            let mut all = Source::all(kind).into_iter();
            all.find(|source| source.kept_as() == kept)
        });
        Self {
            source: kept.unwrap_or(Source::first(kind)),
            mood: None,
            found: None,
            problem: None,
            is_busy: false,
            turn: 0,
        }
    }

    fn clear(&mut self) {
        self.turn += 1;
        self.found = None;
        self.problem = None;
        self.is_busy = false;
    }
}

/// Where a sound of the library goes.
#[derive(Clone, Copy, Debug)]
pub enum Goes {
    ToPlayhead,
    ToLane { start: f64, drop: Drop },
}

pub struct Sounds {
    client: Arc<dyn Client>,
    session: Entity<Session>,
    transport: Entity<Transport>,
    pub kind: LibraryKind,
    shelves: [Shelf; 2],
    /// The online sources that can be searched now.
    keyed: Vec<LibrarySource>,
    folders: Option<Vec<SoundFolder>>,
    pub is_reading_folders: bool,
    pub folders_problem: Option<SharedString>,
    /// The sound that is copied into the project.
    pub adding: Option<String>,
    /// Counts up with everything a list is made of.
    pub version: u64,
    countdown: Option<Task<()>>,
}

impl Sounds {
    pub fn new(
        session: &Entity<Session>,
        transport: &Entity<Transport>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe(session, |this, _, _: &Switched, cx| {
            this.adding = None;
            cx.notify();
        })
        .detach();
        let kept = preferences(cx).sound_sources.clone();
        let shelf = |kind| Shelf::new(kind, kept.get(kind_name(kind)));
        Self {
            client: session.read(cx).client.clone(),
            session: session.clone(),
            transport: transport.clone(),
            kind: LibraryKind::Music,
            shelves: [LibraryKind::Music, LibraryKind::Sfx].map(shelf),
            keyed: vec![LibrarySource::Openverse],
            folders: None,
            is_reading_folders: false,
            folders_problem: None,
            adding: None,
            version: 0,
            countdown: None,
        }
    }

    fn shelf(&self) -> &Shelf {
        &self.shelves[place_of(self.kind)]
    }

    fn shelf_mut(&mut self) -> &mut Shelf {
        &mut self.shelves[place_of(self.kind)]
    }

    pub fn source(&self) -> Source {
        self.shelf().source
    }

    pub fn found(&self) -> Option<&Found> {
        self.shelf().found.as_ref()
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.shelf().problem.as_ref()
    }

    pub fn is_busy(&self) -> bool {
        self.shelf().is_busy
    }

    /// Those that can be chosen now: Freesound needs the user's key.
    pub fn sources(&self) -> Vec<Source> {
        let is_there = |source: &Source| match source {
            Source::Online(source) => self.keyed.contains(source),
            _ => true,
        };
        let all = Source::all(self.kind).into_iter();
        all.filter(|source| is_there(source) || *source == self.source())
            .collect()
    }

    pub fn needs_key(&self) -> bool {
        match self.source() {
            Source::Online(source) => !self.keyed.contains(&source),
            _ => false,
        }
    }

    pub fn moods(&self) -> Vec<&'static QuickSearch> {
        let source = self.source();
        match self.kind {
            LibraryKind::Music => MUSIC_GENRES.iter().collect(),
            LibraryKind::Sfx => EFFECT_CATEGORIES
                .iter()
                .filter(|mood| mood.id != ONLY_BUNDLED || source == Source::Pack)
                .collect(),
        }
    }

    pub fn mood(&self) -> Option<&'static QuickSearch> {
        self.shelf().mood
    }

    pub fn folders(&self) -> Option<Vec<&SoundFolder>> {
        let wants_music = self.source() == Source::MusicApp;
        let folders = self.folders.as_ref()?.iter();
        Some(
            folders
                .filter(|folder| folder.system.is_some() == wants_music)
                .collect(),
        )
    }

    /// The sounds to show for what is typed.
    pub fn list(&self, typed: &str) -> Vec<Sound> {
        match self.source() {
            Source::Pack => entry::bundled(typed.trim(), self.mood().map(|mood| mood.id)),
            Source::Folders | Source::MusicApp => {
                entry::of_folders(&self.folders().unwrap_or_default(), typed)
            }
            Source::Online(_) => {
                let found = self.found().filter(|found| found.result.limit.is_none());
                found.map_or_else(Vec::new, |found| found.sounds.clone())
            }
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.version += 1;
        cx.notify();
    }

    /// Asks what isn't known yet. Nothing goes to the internet for it.
    pub fn look(&mut self, cx: &mut Context<Self>) {
        let answer = call::<LibraryStateNow>(&self.client, Nothing {});
        cx.spawn(async move |this, cx| {
            if let Ok(state) = answer.await {
                this.update(cx, |this, cx| {
                    if this.keyed != state.sources {
                        this.keyed = state.sources;
                        cx.notify();
                    }
                })
                .ok();
            }
        })
        .detach();
        if self.folders.is_none() {
            self.read_folders(false, cx);
        }
    }

    pub fn show_kind(&mut self, kind: LibraryKind, cx: &mut Context<Self>) {
        self.kind = kind;
        self.count_down(cx);
        self.changed(cx);
    }

    pub fn choose_source(&mut self, source: Source, typed: &str, cx: &mut Context<Self>) {
        let name = kind_name(self.kind);
        prefer(cx, |it| {
            it.sound_sources
                .insert(name.to_string(), source.kept_as().to_string());
        });
        let shelf = self.shelf_mut();
        shelf.source = source;
        shelf.clear();
        if source != Source::Pack && shelf.mood.is_some_and(|mood| mood.id == ONLY_BUNDLED) {
            shelf.mood = None;
        }
        self.search(typed, cx);
        self.changed(cx);
    }

    pub fn choose_mood(
        &mut self,
        mood: Option<&'static QuickSearch>,
        typed: &str,
        cx: &mut Context<Self>,
    ) {
        self.shelf_mut().mood = mood;
        self.search(typed, cx);
        self.changed(cx);
    }

    /// What goes to the internet for what is typed: music with its mood, an effect with its kind
    /// when nothing is typed.
    fn words(&self, typed: &str) -> String {
        let typed = typed.trim();
        let mood = self.mood().map(|mood| mood.query);
        let mood = mood.filter(|_| self.kind == LibraryKind::Music || typed.is_empty());
        let parts = [Some(typed).filter(|typed| !typed.is_empty()), mood];
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        parts.join(" ")
    }

    pub fn search(&mut self, typed: &str, cx: &mut Context<Self>) {
        let words = self.words(typed);
        self.ask(words, 1.0, cx);
    }

    pub fn search_again(&mut self, words: String, cx: &mut Context<Self>) {
        self.ask(words, 1.0, cx);
    }

    pub fn more(&mut self, cx: &mut Context<Self>) {
        let next = self
            .found()
            .map(|found| (found.words.clone(), found.result.page + 1.0));
        if let Some((words, page)) = next {
            self.ask(words, page, cx);
        }
    }

    fn ask(&mut self, words: String, page: f64, cx: &mut Context<Self>) {
        let Source::Online(source) = self.source() else {
            return;
        };
        if words.is_empty() || self.needs_key() {
            return;
        }
        let kind = self.kind;
        let shelf = self.shelf_mut();
        shelf.turn += 1;
        shelf.is_busy = true;
        shelf.problem = None;
        let turn = shelf.turn;
        let asked = LibrarySearch {
            kind,
            query: words.clone(),
            source: Some(source),
            licence: None,
            length: None,
            songs: None,
            page: Some(page),
        };
        let answer = call::<LibraryFind>(&self.client, asked);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| this.answered(kind, turn, words, answer, cx))
                .ok();
        })
        .detach();
        cx.notify();
    }

    fn answered(
        &mut self,
        kind: LibraryKind,
        turn: u64,
        words: String,
        answer: Result<LibraryResult, Refusal>,
        cx: &mut Context<Self>,
    ) {
        let shelf = &mut self.shelves[place_of(kind)];
        if shelf.turn != turn {
            return;
        }
        shelf.is_busy = false;
        match answer {
            Ok(result) => {
                let mut next = Found::new(words, result);
                let goes_on = next.result.page > 1.0 && next.result.limit.is_none();
                let before = shelf.found.take();
                let before = before.filter(|before| goes_on && before.words == next.words);
                if let Some(before) = before {
                    next.sounds.splice(..0, before.sounds);
                }
                shelf.found = Some(next);
            }
            Err(refusal) => shelf.problem = Some(refusal.message.into()),
        }
        self.count_down(cx);
        self.changed(cx);
    }

    /// Says every second how long a source takes no searches, and forgets it when it does again.
    fn count_down(&mut self, cx: &mut Context<Self>) {
        let is_limited = self.found().is_some_and(|found| found.limit().is_some());
        self.countdown = is_limited.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let goes_on = this.update(cx, |this, cx| {
                        let left = this.found().and_then(Found::limit);
                        let is_over = left.is_none_or(|(_, left)| left <= 0.0);
                        if is_over {
                            this.shelf_mut().found = None;
                            this.version += 1;
                        }
                        cx.notify();
                        !is_over
                    });
                    if !goes_on.unwrap_or(false) {
                        return;
                    }
                }
            })
        });
    }

    pub fn read_folders(&mut self, is_rescan: bool, cx: &mut Context<Self>) {
        let asked = SoundFoldersAsked {
            rescan: is_rescan.then_some(true),
        };
        self.ask_folders::<LibraryFolders>(asked, cx);
    }

    pub fn add_folder(&mut self, folder: &Path, cx: &mut Context<Self>) {
        let path = folder.display().to_string();
        self.ask_folders::<LibraryFolderAdd>(FolderAt { path }, cx);
    }

    pub fn add_music_library(&mut self, cx: &mut Context<Self>) {
        self.add_folder(Path::new(MUSIC_APP), cx);
    }

    pub fn remove_folder(&mut self, id: String, cx: &mut Context<Self>) {
        self.ask_folders::<LibraryFolderRemove>(WhichFolder { id }, cx);
    }

    fn ask_folders<M>(&mut self, input: M::Input, cx: &mut Context<Self>)
    where
        M: uncut_protocol::Method<Output = Vec<SoundFolder>>,
    {
        self.is_reading_folders = true;
        self.folders_problem = None;
        let answer = call::<M>(&self.client, input);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.is_reading_folders = false;
                match answer {
                    Ok(folders) => this.folders = Some(folders),
                    Err(refusal) => this.folders_problem = Some(refusal.message.into()),
                }
                this.changed(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// A sound as the plans take it, with its file or before it has one.
    pub fn planned(&self, sound: &Sound, board: &Board) -> LibrarySound {
        let desk = board.desk();
        let here = desk.media_from_library(&sound.id);
        let frames = here.and_then(|media| media.probe.as_ref()?.frames);
        let seconds = frames.map(|frames| frames / board.fps);
        LibrarySound {
            library_id: sound.id.clone(),
            name: here.map_or_else(|| sound.title.to_string(), |media| media.name.clone()),
            path: Some(sound.title.to_string()),
            seconds: seconds.or(sound.seconds).unwrap_or(UNKNOWN_SECONDS),
            source: None,
            is_music: self.kind == LibraryKind::Music,
        }
    }

    /// Copies a sound into the project, unless it is there, and puts it on the timeline in the same
    /// edit.
    pub fn add(&mut self, sound: &Sound, goes: Goes, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let (Some(board), false) = (session.kept_board(), self.adding.is_some()) else {
            return;
        };
        let planned = self.planned(sound, &board);
        let is_here = board.desk().media_from_library(&sound.id).is_some();
        let plan = self.plan(&planned, goes, cx);
        if is_here || plan.as_ref().is_some_and(Result::is_err) {
            self.edit(plan, window, cx);
            return;
        }
        let dir = self.dir(cx);
        self.adding = Some(sound.id.clone());
        let asked = WhichSound {
            id: sound.id.clone(),
        };
        let answer = call::<LibraryAdd>(&self.client, asked);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                if this.dir(cx) != dir {
                    return;
                }
                this.adding = None;
                match answer {
                    Ok(added) => {
                        let plan = this.plan(&with_file(planned, added), goes, cx);
                        this.edit(plan, window, cx);
                    }
                    Err(refusal) => this.edit(Some(Err(refusal.message)), window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn dir(&self, cx: &App) -> Option<String> {
        let open = self.session.read(cx).open();
        open.map(|open| open.snapshot.dir.clone())
    }

    fn plan(&self, sound: &LibrarySound, goes: Goes, cx: &App) -> Option<Planned> {
        let board = self.session.read(cx).kept_board()?;
        Some(match goes {
            Goes::ToPlayhead => {
                let playhead = self.transport.read(cx).player().position().frame;
                add_sound(&board, sound, playhead)
            }
            Goes::ToLane { start, drop } => drop_sound(&board, sound, start, drop, None::<&Snap>),
        })
    }

    fn edit(&self, plan: Option<Planned>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(plan) = plan {
            self.session
                .update(cx, |session, cx| session.edit(plan, window, cx));
        }
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.adding.is_some() || self.is_reading_folders || self.is_busy()
    }
}

/// Drawn under the pointer for a file whose length is known only once it is in the project.
const UNKNOWN_SECONDS: f64 = 5.0;

fn with_file(sound: LibrarySound, added: AddedSound) -> LibrarySound {
    LibrarySound {
        name: added.name,
        path: Some(added.path),
        seconds: added.seconds,
        source: Some(added.source.into_iter().collect()),
        ..sound
    }
}

fn kind_name(kind: LibraryKind) -> &'static str {
    match kind {
        LibraryKind::Music => "music",
        LibraryKind::Sfx => "sfx",
    }
}
