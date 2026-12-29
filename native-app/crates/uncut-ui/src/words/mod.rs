//! The words of the timeline: which are read, which are picked, and the edits made by them.

mod cut;
mod page;

use std::ops::Range;
use std::sync::Arc;

use gpui::{AppContext as _, Context, Entity, SharedString, Subscription, Task};
use uncut_core::plan::Desk;
use uncut_core::transcript::{HeardWords, SourceChoice, TranscriptScope, USUAL_PAUSE};
use uncut_model::{CaptionMode, Id, ItemType, Project};

pub use self::cut::Sweep;
#[cfg(test)]
pub use self::page::Word;
pub use self::page::{Block, Key, Page};
use crate::analyses::{Analyses, Spoken};
use crate::session::{Session, Switched};
use crate::timeline::board::Board;
use crate::transport::Transport;

/// The shortest pauses that can be taken out, in seconds.
pub const PAUSES: [f64; 6] = [0.3, 0.5, 0.8, 1.0, 1.5, 2.0];

/// What a sweep over the whole edit would take.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Find {
    pub count: usize,
    pub seconds: f64,
    /// Those that touch the words around them, which a sweep leaves.
    pub stuck: usize,
}

/// Whose words are read.
#[derive(Clone, Debug, Default, PartialEq)]
enum Reading {
    /// Where the speech is, with the item off the main track that was found last.
    #[default]
    Found,
    Main,
    /// An item off the main track.
    Item(Id),
}

/// How captions were made last.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionChoice {
    pub mode: CaptionMode,
    pub look: String,
}

#[derive(Clone, PartialEq)]
struct Basis {
    project: *const Project,
    results: u64,
    reading: Reading,
}

pub struct Words {
    session: Entity<Session>,
    analyses: Entity<Analyses>,
    transport: Entity<Transport>,
    /// Somebody looks at them.
    is_shown: bool,
    reading: Reading,
    /// The selected item that was followed last.
    followed: Option<Id>,
    scope: Option<TranscriptScope>,
    pub choices: Vec<SourceChoice>,
    page: Arc<Page>,
    heard: Option<(u64, Arc<HeardWords>)>,
    made_of: Option<Basis>,
    picked: Option<(Key, Key)>,
    pub least_pause: f64,
    pub captions: CaptionChoice,
    /// None until they are counted.
    pub fillers: Option<Find>,
    pub pauses: Option<Find>,
    counts: Option<Task<()>>,
    /// The sound is being measured for a cut.
    pub is_measuring: bool,
    _follows: [Subscription; 3],
}

fn find_board(session: &Session) -> Option<Arc<Board>> {
    session.kept_board()
}

impl Words {
    pub fn new(
        session: &Entity<Session>,
        analyses: &Entity<Analyses>,
        transport: &Entity<Transport>,
        cx: &mut Context<Self>,
    ) -> Self {
        let follows = [
            cx.observe(session, |this, _, cx| this.follow_selection(cx)),
            cx.observe(analyses, |this, _, cx| {
                this.refresh(cx);
                cx.notify();
            }),
            cx.subscribe(session, |this, _, _: &Switched, cx| this.switch(cx)),
        ];
        Self {
            session: session.clone(),
            analyses: analyses.clone(),
            transport: transport.clone(),
            is_shown: false,
            reading: Reading::Found,
            followed: None,
            scope: None,
            choices: Vec::new(),
            page: Arc::default(),
            heard: None,
            made_of: None,
            picked: None,
            least_pause: USUAL_PAUSE,
            captions: CaptionChoice {
                mode: CaptionMode::Line,
                look: uncut_core::captions::DEFAULT_LOOK.to_string(),
            },
            fillers: None,
            pauses: None,
            counts: None,
            is_measuring: false,
            _follows: follows,
        }
    }

    fn switch(&mut self, cx: &mut Context<Self>) {
        self.reading = Reading::Found;
        self.followed = None;
        self.scope = None;
        self.picked = None;
        self.made_of = None;
        self.page = Arc::default();
        self.refresh(cx);
        cx.notify();
    }

    /// Words that nobody sees aren't followed, and can't be cut by mistake.
    pub fn show(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        if self.is_shown == is_shown {
            return;
        }
        self.is_shown = is_shown;
        match is_shown {
            true => {
                self.follow_selection(cx);
                self.refresh(cx);
            }
            false => self.picked = None,
        }
        cx.notify();
    }

    /// One selection at a time, so that Delete means one thing. An item that is selected off the
    /// main track is read when it speaks, and one on it leads back to the main track.
    fn follow_selection(&mut self, cx: &mut Context<Self>) {
        if !self.is_shown {
            return;
        }
        let session = self.session.read(cx);
        let has_selection = !session.selected.is_empty() || session.gap.is_some();
        let first = session.selected.first().cloned();
        if has_selection && self.picked.take().is_some() {
            cx.notify();
        }
        if self.followed != first {
            self.followed.clone_from(&first);
            if let Some((board, item)) = find_board(self.session.read(cx)).zip(first) {
                let analyses = self.analyses.clone();
                self.read_with(board.desk(), &item, analyses.read(cx));
            }
        }
        self.refresh(cx);
    }

    fn read_with(&mut self, desk: &Desk, item: &str, analyses: &Analyses) {
        let Some(spot) = desk.find(item) else { return };
        if matches!(spot.item.item_type, ItemType::Text | ItemType::Captions) {
            return;
        }
        let is_on_main = spot.is_main() || desk.mates(item).any(|mate| mate.is_main());
        if is_on_main && self.reading != Reading::Main {
            self.reading = Reading::Found;
            self.scope = None;
        } else if !is_on_main && self.may_read(desk, item, analyses) {
            self.reading = Reading::Item(item.to_string());
        }
    }

    /// Music that is selected doesn't take the place of the speech.
    fn may_read(&self, desk: &Desk, item: &str, analyses: &Analyses) -> bool {
        desk.transcript_scope(item).is_some_and(|scope| {
            let speech = analyses.transcribed().get(&scope.media);
            speech.is_some_and(|speech| !speech.transcript.words.is_empty())
                || (self.page.words.is_empty() && desk.speaking_on_main().is_empty())
        })
    }

    /// What is read: what was chosen, or where the speech is. Main comes first, and what was found
    /// stays while it has words.
    fn find_scope(
        &self,
        desk: &Desk,
        analyses: &Analyses,
        heard: &HeardWords,
    ) -> Option<TranscriptScope> {
        match &self.reading {
            Reading::Main => return None,
            Reading::Item(item) => return desk.transcript_scope(item),
            Reading::Found => {}
        }
        let speaks =
            |scope: Option<&TranscriptScope>| !heard.on_timeline(desk.project(), scope).is_empty();
        let scopes = || self.choices.iter().map(|choice| &choice.scope);
        let found = self.scope.as_ref();
        let found = found.and_then(|found| scopes().find(|scope| scope.media == found.media));
        if let Some(found) = found.filter(|scope| speaks(Some(scope))) {
            return Some(found.clone());
        }
        let is_read = |media: &Id| matches!(analyses.spoken(media), Some(Spoken::Reading));
        if speaks(None) || desk.media_on_main().iter().any(is_read) {
            return None;
        }
        let speaking = scopes().find(|scope| speaks(Some(scope)));
        let any = || {
            scopes()
                .next()
                .filter(|_| desk.speaking_on_main().is_empty())
        };
        speaking.or_else(any).cloned()
    }

    /// Makes the page again when what it is made of has changed.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.is_shown {
            return;
        }
        let Some(board) = find_board(self.session.read(cx)) else {
            return;
        };
        let results = self.analyses.read(cx).version;
        let basis = Basis {
            project: Arc::as_ptr(&board.project),
            results,
            reading: self.reading.clone(),
        };
        if self.made_of.as_ref() == Some(&basis) {
            return;
        }
        let desk = board.desk();
        self.choices = desk.source_choices();
        let analyses = self.analyses.read(cx);
        let kept = self.heard.take().filter(|(version, _)| *version == results);
        let heard = kept.map_or_else(
            || Arc::new(HeardWords::new(analyses.transcribed())),
            |(_, heard)| heard,
        );
        self.scope = self.find_scope(desk, analyses, &heard);
        let mut media = self.media(desk);
        if self.reading == Reading::Found {
            media.extend(desk.media_on_main());
            media.extend(self.choices.iter().map(|choice| choice.scope.media.clone()));
        }
        self.analyses
            .update(cx, |analyses, cx| analyses.need_words(&media, cx));
        let analyses = self.analyses.read(cx);
        self.page = Arc::new(Page::new(desk, analyses, &heard, self.scope.as_ref()));
        self.heard = Some((results, heard));
        self.made_of = Some(basis);
        self.count(cx);
        cx.notify();
    }

    /// The media whose words are read.
    pub fn media(&self, desk: &Desk) -> Vec<Id> {
        match &self.scope {
            Some(scope) => vec![scope.media.clone()],
            None => desk.media_on_main(),
        }
    }

    /// Words of the media read here are still on their way.
    pub fn is_transcribing(&self, cx: &gpui::App) -> bool {
        let Some(board) = find_board(self.session.read(cx)) else {
            return false;
        };
        let analyses = self.analyses.read(cx);
        let media = self.media(board.desk());
        media.iter().any(|id| analyses.is_transcribing(id, cx))
    }

    /// The media read here whose words have the times of an older Uncut.
    pub fn with_old_times(&self, cx: &gpui::App) -> Vec<Id> {
        let Some(board) = find_board(self.session.read(cx)) else {
            return Vec::new();
        };
        let transcribed = self.analyses.read(cx).transcribed();
        let is_old = |media: &Id| {
            let speech = transcribed.get(media);
            speech.is_some_and(|speech| speech.transcript.has_old_times)
        };
        let mut media = self.media(board.desk());
        media.retain(is_old);
        media
    }

    pub fn page(&self) -> &Arc<Page> {
        &self.page
    }

    /// The choice of whose words are read now. None for the main track.
    pub fn chosen_source(&self) -> Option<usize> {
        let scope = self.scope.as_ref()?;
        self.choices
            .iter()
            .position(|choice| choice.scope == *scope)
    }

    pub fn choose_source(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let choice = index.and_then(|index| self.choices.get(index));
        self.reading = choice.map_or(Reading::Main, |it| Reading::Item(it.item.clone()));
        self.picked = None;
        self.refresh(cx);
        cx.notify();
    }

    pub fn set_least_pause(&mut self, seconds: f64, cx: &mut Context<Self>) {
        self.least_pause = seconds;
        self.pauses = None;
        self.count(cx);
        cx.notify();
    }

    /// Finds what a sweep would take. The planning runs beside the interface.
    fn count(&mut self, cx: &mut Context<Self>) {
        let Some(board) = find_board(self.session.read(cx)) else {
            return;
        };
        let transcribed = self.analyses.read(cx).transcribed().clone();
        let (scope, least) = (self.scope.clone(), self.least_pause);
        let counted = cx.background_spawn(async move {
            let desk = board.desk();
            let fps = desk.project().canvas.fps;
            let find = |cut: Result<uncut_core::transcript::TranscriptCut, String>, fillers| {
                let cut = cut.unwrap_or_default();
                Find {
                    count: if fillers { cut.fillers } else { cut.pauses },
                    seconds: cut.removed / fps,
                    stuck: cut.stuck_fillers,
                }
            };
            let fillers = desk.remove_fillers(&transcribed, scope.as_ref());
            let pauses = desk.remove_pauses(&transcribed, least, scope.as_ref());
            (find(fillers, true), find(pauses, false))
        });
        self.counts = Some(cx.spawn(async move |this, cx| {
            let (fillers, pauses) = counted.await;
            this.update(cx, |this, cx| {
                this.counts = None;
                (this.fillers, this.pauses) = (Some(fillers), Some(pauses));
                cx.notify();
            })
            .ok();
        }));
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.counts.is_some() || self.is_measuring
    }

    pub fn picked(&self) -> Range<usize> {
        let picked = self.picked.as_ref();
        picked.map_or(0..0, |picked| self.page.between(picked))
    }

    /// Picks one word, or as many as there are up to it.
    pub fn pick(&mut self, place: usize, extends: bool, cx: &mut Context<Self>) {
        let Some(key) = self.page.key(place) else {
            return;
        };
        let first = self.picked.take().filter(|_| extends).map(|it| it.0);
        self.picked = Some((first.unwrap_or_else(|| key.clone()), key));
        self.session
            .update(cx, |session, cx| session.set_selection(Vec::new(), cx));
        cx.notify();
    }

    pub fn pick_all(&mut self, cx: &mut Context<Self>) {
        if let Some(last) = self.page.words.len().checked_sub(1) {
            self.pick(0, false, cx);
            self.pick(last, true, cx);
        }
    }

    /// The word that moves when the picked ones grow.
    pub fn moving_end(&self) -> Option<usize> {
        self.page.find(&self.picked.as_ref()?.1)
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if self.picked.take().is_some() {
            cx.notify();
        }
    }

    /// Goes to where a word is heard.
    pub fn go_to(&self, place: usize, cx: &mut Context<Self>) {
        if let Some(word) = self.page.words.get(place) {
            let frame = word.from;
            self.transport
                .update(cx, |transport, cx| transport.seek(frame, cx));
        }
    }

    /// The picked words with the frame at which they begin.
    pub fn quote(&self) -> Option<(SharedString, f64)> {
        let picked = self.picked();
        let words = self.page.words.get(picked.clone())?;
        let from = words.iter().map(|word| word.from).reduce(f64::min)?;
        Some((self.page.text(picked).into(), from))
    }
}
