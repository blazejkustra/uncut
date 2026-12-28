//! The open project as a window sees it: the newest snapshot, what is selected in it, and the
//! edits on their way.

mod ahead;
mod inside;

use std::sync::Arc;

use gpui::{App, Context, SharedString, Window};
use tokio::sync::mpsc;
use uncut_core::Timeline;
use uncut_model::{Id, Project};
use uncut_protocol::{
    Client, CopyFor, Edit, HistoryJump, Method, NewProject, Nothing, ProjectAt, ProjectClose,
    ProjectCopy, ProjectCreate, ProjectEdit, ProjectOpen, ProjectOpenLastGood, ProjectRedo,
    ProjectReload, ProjectSnapshot, ProjectSubscribe, ProjectUndo, Refusal, RevisionAt,
    Subscription, call, subscribe,
};

use self::ahead::{Kind, State, Step, Versions, undo_of_first};
use self::inside::Level;
use crate::names::Names;
use crate::parts::{Popups, Toast};
use crate::shell::broken;
use crate::timeline::board::{Board, Gap};
use crate::timeline::plan::{Plan, Planned, resize_copy};

pub struct Open {
    pub snapshot: ProjectSnapshot,
    versions: Versions,
}

impl Open {
    pub fn board(&self) -> &Arc<Board> {
        &self.versions.now.board
    }
}

struct Draft {
    board: Arc<Board>,
    /// None when only the lanes show it.
    timeline: Option<Arc<Timeline>>,
    /// What the viewer calls the earlier version that it shows.
    version: Option<SharedString>,
}

pub struct Session {
    pub client: Arc<dyn Client>,
    open: Option<Open>,
    /// The project with a drag already in it, or another one that is looked at.
    draft: Option<Draft>,
    /// The edit of the words in a field that is still typed into.
    typed: Option<Plan>,
    /// What the user did and the service has yet to answer, oldest first.
    steps: Vec<Step>,
    /// The project after those steps.
    ahead: Option<State>,
    last_step: u64,
    /// The opened sequences, each inside of the one before.
    levels: Vec<Level>,
    /// The timeline of the innermost one.
    inside: Option<State>,
    /// A change of somebody else that came while an answer was awaited.
    heard: Option<ProjectSnapshot>,
    pub selected: Vec<Id>,
    pub gap: Option<Gap>,
    /// The chosen cut, by the item after it.
    pub cut: Option<Id>,
    /// The folder of the project that is being opened.
    opening: Option<String>,
    /// Folders of projects that were not there when they should have opened.
    lost: Vec<String>,
    /// The last edit, when it couldn't be written.
    unsaved: Option<Unsaved>,
    names: Names,
    /// What lies over the main track follows its footage.
    overlays_follow: bool,
    /// It was just made, and nothing was done in it.
    begins: bool,
    /// How many answers of the service are still to come.
    asked: usize,
    _updates: Subscription,
}

impl Draft {
    fn new(plan: &Plan, board: &Board) -> Self {
        let timeline = plan.changed(board).map(Arc::new);
        let board = match &timeline {
            Some(timeline) => Board::new(timeline),
            None => plan.preview(board),
        };
        Self {
            board: Arc::new(board),
            timeline,
            version: None,
        }
    }
}

struct Unsaved {
    edit: Edit,
    why: SharedString,
}

/// Why the project on the disk is behind.
pub struct Trouble {
    pub why: SharedString,
    pub can_retry: bool,
}

/// What a message about a refused step is about. A later step that works settles it.
const REFUSED: &str = "a refused step";

/// A refusal that is about the file and says nothing against the edit.
fn is_about_the_file(refusal: &Refusal) -> bool {
    matches!(refusal.reason.as_str(), "io" | "changed-on-disk")
}

/// The open project became another one, or none.
pub struct Switched;
/// A draft came, changed or went, and the picture with it.
pub struct Drafted;
/// The window went into a sequence or out of one, and the playhead goes to a frame of the timeline
/// that it shows now.
pub struct Entered {
    pub frame: f64,
}
/// The project changed: the player needs the new timeline.
pub struct Edited;

impl gpui::EventEmitter<Switched> for Session {}
impl gpui::EventEmitter<Edited> for Session {}
impl gpui::EventEmitter<Entered> for Session {}
impl gpui::EventEmitter<Drafted> for Session {}

impl Session {
    pub fn new(client: Arc<dyn Client>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<ProjectSubscribe>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(update) = receive.recv().await {
                let taken = this.update_in(cx, |this, window, cx| match update {
                    Ok(snapshot) => this.hear(snapshot, cx),
                    Err(refusal) => this.complain(&refusal, window, cx),
                });
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            client,
            open: None,
            draft: None,
            typed: None,
            steps: Vec::new(),
            ahead: None,
            last_step: 0,
            levels: Vec::new(),
            inside: None,
            heard: None,
            selected: Vec::new(),
            gap: None,
            cut: None,
            opening: None,
            lost: Vec::new(),
            unsaved: None,
            names: Names::default(),
            overlays_follow: true,
            begins: false,
            asked: 0,
            _updates: updates,
        }
    }

    pub fn open(&self) -> Option<&Open> {
        self.open.as_ref()
    }

    /// What to draw: the draft while there is one.
    pub fn board(&self) -> Option<Arc<Board>> {
        let draft = self.draft.as_ref().map(|draft| draft.board.clone());
        draft.or_else(|| self.kept_board())
    }

    /// What to play: the draft while there is one.
    pub fn timeline(&self) -> Option<Arc<Timeline>> {
        let draft = self.draft.as_ref().and_then(|draft| draft.timeline.clone());
        draft.or_else(|| Some(self.kept()?.timeline.clone()))
    }

    /// What the window works on: the film, or the sequence that is opened.
    fn kept(&self) -> Option<&State> {
        self.inside.as_ref().or_else(|| self.film())
    }

    /// The project with every edit of the user in it, also those on their way.
    fn film(&self) -> Option<&State> {
        let answered = self.open.as_ref().map(|open| &open.versions.now);
        self.ahead.as_ref().or(answered)
    }

    /// What edits are planned on.
    pub fn kept_board(&self) -> Option<Arc<Board>> {
        self.kept().map(|state| state.board.clone())
    }

    pub fn name(&self) -> SharedString {
        let name = self.open.as_ref().map(|open| &open.snapshot.project.name);
        name.map(|name| SharedString::from(name.clone()))
            .unwrap_or_default()
    }

    /// A label of the history, with the names of items in place of their ids.
    pub fn in_words(&self, label: &str) -> String {
        self.names.read(label)
    }

    /// What an agent wrote, with the names of items in place of their ids.
    pub fn in_prose(&self, text: &str) -> String {
        self.names.read_prose(text)
    }

    /// Takes a change of the open project, after the answers that are still to come: they are older.
    fn hear(&mut self, snapshot: Option<ProjectSnapshot>, cx: &mut Context<Self>) {
        match snapshot {
            Some(snapshot) if self.is_sending() && self.is_of_open(&snapshot) => {
                self.heard = Some(snapshot);
            }
            snapshot => self.take(snapshot, cx),
        }
    }

    fn is_of_open(&self, snapshot: &ProjectSnapshot) -> bool {
        let open = self.open.as_ref();
        open.is_some_and(|open| open.snapshot.dir == snapshot.dir)
    }

    pub fn take(&mut self, snapshot: Option<ProjectSnapshot>, cx: &mut Context<Self>) {
        match snapshot {
            Some(snapshot) => self.take_after(None, snapshot, cx),
            None if self.open.take().is_some() => {
                self.forget_selection();
                cx.emit(Switched);
                cx.notify();
            }
            None => {}
        }
    }

    /// Takes the project as it is after a step of the user, or after something else.
    fn take_after(
        &mut self,
        step: Option<&Kind>,
        snapshot: ProjectSnapshot,
        cx: &mut Context<Self>,
    ) {
        let same = self.is_of_open(&snapshot);
        let before = self.open.take().filter(|_| same);
        if let Some(open) = &before
            && open.snapshot.revision >= snapshot.revision
        {
            self.open = before;
            self.look_ahead(cx);
            self.take_file_problem(snapshot, cx);
            return;
        }
        self.unsaved = None;
        let now = State::new(Timeline::new(&snapshot.project));
        if !same {
            self.names = Names::default();
        }
        self.names.learn(&now.board);
        let was_edit = matches!(step, Some(Kind::Edit(_)));
        let next_to = |open: &Open| open.snapshot.revision + 1 == snapshot.revision;
        let versions = match (step, before.filter(next_to)) {
            (Some(step), Some(mut open)) => {
                open.versions.go(step, now);
                open.versions
            }
            _ => Versions::new(now),
        };
        self.open = Some(Open { snapshot, versions });
        if !same {
            self.forget_selection();
            cx.emit(Switched);
            cx.notify();
            return;
        }
        if !was_edit {
            self.draft = None;
        }
        self.ahead = self.after_steps();
        self.look_inside(cx);
        self.keep_selection();
        cx.emit(Edited);
        cx.notify();
    }

    fn after_steps(&self) -> Option<State> {
        let versions = &self.open.as_ref()?.versions;
        (!self.steps.is_empty()).then(|| versions.after(self.steps.iter()))
    }

    /// Shows the project with the steps that have no answer yet.
    fn look_ahead(&mut self, cx: &mut Context<Self>) {
        let was_ahead = self.ahead.is_some();
        self.ahead = self.after_steps();
        if was_ahead || self.ahead.is_some() {
            self.look_inside(cx);
            self.keep_selection();
            cx.emit(Drafted);
        }
        cx.notify();
    }

    /// Lets go of what isn't in the project any more.
    fn keep_selection(&mut self) {
        let Some(board) = self.kept_board() else {
            return;
        };
        self.selected.retain(|id| board.find(id).is_some());
        self.gap = self
            .gap
            .take()
            .and_then(|gap| board.gap_before(&gap.track, &gap.next));
        self.cut = self.cut.take().filter(|cut| {
            let cuts = board.desk().cuts();
            cuts.iter().any(|it| it.item == *cut)
        });
    }

    /// The file can break and heal while the project stays as it is.
    fn take_file_problem(&mut self, next: ProjectSnapshot, cx: &mut Context<Self>) {
        let Some(open) = &mut self.open else { return };
        let is_news = open.snapshot.file_problem != next.file_problem;
        if is_news && open.snapshot.revision == next.revision {
            open.snapshot.file_problem = next.file_problem;
            cx.notify();
        }
    }

    pub fn trouble(&self) -> Option<Trouble> {
        let of_edit = self.unsaved.as_ref().map(|it| Trouble {
            why: it.why.clone(),
            can_retry: true,
        });
        of_edit.or_else(|| {
            let why = self.open.as_ref()?.snapshot.file_problem.clone()?;
            Some(Trouble {
                why: why.into(),
                can_retry: false,
            })
        })
    }

    /// Sends the edit again that couldn't be written.
    pub fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Unsaved { edit, .. }) = self.unsaved.take() {
            self.send_edit(edit, window, cx);
        }
    }

    /// Reads the file again, as somebody else changed it.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask::<ProjectReload>(Nothing {}, window, cx);
    }

    pub fn begins(&self) -> bool {
        self.begins
    }

    pub fn end_beginning(&mut self) {
        self.begins = false;
    }

    pub fn is_opening(&self, dir: &str) -> bool {
        self.opening.as_deref() == Some(dir)
    }

    pub fn is_opening_any(&self) -> bool {
        self.opening.is_some()
    }

    /// A change of the open project isn't on the disk yet.
    pub fn is_sending(&self) -> bool {
        self.asked > 0 && self.opening.is_none() && self.open.is_some()
    }

    /// A drag or a sent edit shows in place of the project.
    pub fn is_drafting(&self) -> bool {
        self.draft.is_some() || self.ahead.is_some()
    }

    pub fn is_lost(&self, dir: &str) -> bool {
        self.lost.iter().any(|it| it == dir)
    }

    fn forget_selection(&mut self) {
        self.selected.clear();
        (self.gap, self.cut) = (None, None);
        self.draft = None;
        self.unsaved = None;
        self.steps.clear();
        (self.ahead, self.heard) = (None, None);
        (self.levels, self.inside) = (Vec::new(), None);
    }

    fn complain(&self, refusal: &Refusal, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.names.read_prose(&refusal.message);
        window.defer(cx, move |window, cx| {
            Popups::toast(Toast::error(text), window, cx);
        });
    }

    pub fn say(text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.into();
        window.defer(cx, move |window, cx| {
            Popups::toast(Toast::new(text), window, cx);
        });
    }

    fn ask<M>(&mut self, input: M::Input, window: &mut Window, cx: &mut Context<Self>)
    where
        M: Method<Output = ProjectSnapshot>,
    {
        self.ask_then::<M>(input, Self::take_answer, window, cx);
    }

    fn take_answer(
        &mut self,
        answer: Result<ProjectSnapshot, Refusal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(snapshot) => self.take(Some(snapshot), cx),
            Err(refusal) => {
                self.set_draft(None, cx);
                self.complain(&refusal, window, cx);
            }
        }
    }

    fn ask_then<M>(
        &mut self,
        input: M::Input,
        then: impl FnOnce(&mut Self, Result<ProjectSnapshot, Refusal>, &mut Window, &mut Context<Self>)
        + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) where
        M: Method<Output = ProjectSnapshot>,
    {
        let answer = call::<M>(&self.client, input);
        self.asked += 1;
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                this.opening = None;
                this.asked -= 1;
                cx.notify();
                then(this, answer, window, cx);
                this.go_on(window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Takes what was held back until the last answer, and sends the next step that waits.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.asked == 0
            && let Some(heard) = self.heard.take()
        {
            self.take(Some(heard), cx);
        }
        while self.asked == 0 && !self.steps.is_empty() {
            self.send_step(0, window, cx);
        }
    }

    /// Edits go out at once. An undo or redo waits for the answers, as only then it is known
    /// whether there is something to take back, and everything after it waits for its turn.
    fn step(&mut self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let is_next = self.steps.iter().all(|step| step.is_sent);
        let goes_now = is_next && (matches!(kind, Kind::Edit(_)) || !self.is_sending());
        self.last_step += 1;
        self.steps.push(Step {
            id: self.last_step,
            kind,
            is_sent: false,
        });
        if goes_now {
            self.send_step(self.steps.len() - 1, window, cx);
        }
        self.look_ahead(cx);
    }

    fn send_step(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let nothing = match self.steps[at].kind {
            Kind::Undo => self.nothing_to_undo(),
            Kind::Redo => self.nothing_to_redo(),
            Kind::Edit(_) => None,
        };
        if let Some(reason) = nothing {
            self.steps.remove(at);
            self.look_ahead(cx);
            Self::say(reason, window, cx);
            return;
        }
        let step = &mut self.steps[at];
        step.is_sent = true;
        let (id, kind) = (step.id, step.kind.clone());
        let open = self.open.as_ref();
        let project = open.map_or(String::new(), |open| open.snapshot.dir.clone());
        let then = move |this: &mut Self,
                         answer: Result<_, Refusal>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            this.end_step(id, project, answer, window, cx);
        };
        match kind {
            Kind::Undo => self.ask_then::<ProjectUndo>(Nothing {}, then, window, cx),
            Kind::Redo => self.ask_then::<ProjectRedo>(Nothing {}, then, window, cx),
            Kind::Edit(edit) => self.ask_then::<ProjectEdit>(edit, then, window, cx),
        }
    }

    fn end_step(
        &mut self,
        id: u64,
        project: String,
        answer: Result<ProjectSnapshot, Refusal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.steps.iter().position(|step| step.id == id);
        let step = at.map(|at| self.steps.remove(at).kind);
        let refusal = match answer {
            Ok(snapshot) => {
                self.take_after(step.as_ref(), snapshot, cx);
                window.defer(cx, |window, cx| Popups::settle(REFUSED, window, cx));
                return;
            }
            Err(refusal) => refusal,
        };
        if let (Some(at), Some(Kind::Edit(edit))) = (at, step) {
            if let Some(undo) = undo_of_first(&self.steps[at..]) {
                self.steps.remove(at + undo);
            }
            if is_about_the_file(&refusal) {
                let why = refusal.message.clone().into();
                self.unsaved = Some(Unsaved { edit, why });
            }
        }
        self.set_draft(None, cx);
        self.look_ahead(cx);
        let text = self.names.read_prose(&refusal.message);
        let toast = Toast::error(text).of(project).about(REFUSED);
        window.defer(cx, move |window, cx| {
            Popups::toast(toast, window, cx);
        });
    }

    /// Whoever asked hears whether it is made, and says why if it isn't.
    pub fn create(
        &mut self,
        project: NewProject,
        answered: impl FnOnce(Result<(), Refusal>, &mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let then = |this: &mut Self,
                    answer: Result<ProjectSnapshot, Refusal>,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            let made = answer.map(|snapshot| {
                this.begins = true;
                this.take(Some(snapshot), cx);
            });
            window.defer(cx, move |window, cx| answered(made, window, cx));
        };
        self.ask_then::<ProjectCreate>(project, then, window, cx);
    }

    /// Goes on in a copy with another shape. What is in it goes along unless every place is to stay.
    pub fn copy_for(
        &mut self,
        shape: CopyFor,
        keeps_places: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let size = (shape.width, shape.height);
        let answer = call::<ProjectCopy>(&self.client, shape);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(snapshot) => {
                    this.take(Some(snapshot), cx);
                    let board = this.kept_board();
                    if let Some(board) = board {
                        let plan = resize_copy(&board, size, keeps_places);
                        this.edit(Ok(plan), window, cx);
                    }
                }
                Err(refusal) => this.complain(&refusal, window, cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn open_at(&mut self, dir: String, window: &mut Window, cx: &mut Context<Self>) {
        self.opening = Some(dir.clone());
        self.begins = false;
        self.lost.retain(|it| *it != dir);
        cx.notify();
        let wanted = dir.clone();
        let then = move |this: &mut Self,
                         answer: Result<ProjectSnapshot, Refusal>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            match &answer {
                Err(refusal) if refusal.reason == "missing" => this.lost.push(wanted),
                Err(refusal) if refusal.reason == "invalid" => {
                    let why = refusal.message.clone();
                    return Self::tell_broken(wanted, why.into(), window, cx);
                }
                _ => {}
            }
            this.take_answer(answer, window, cx);
        };
        self.ask_then::<ProjectOpen>(ProjectAt { dir }, then, window, cx);
    }

    fn tell_broken(dir: String, why: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        window.defer(cx, move |window, cx| {
            broken::show(&this, dir, why, window, cx)
        });
    }

    /// What is wrong with the file of the open project, and what can be done.
    pub fn mend(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let why = open.snapshot.file_problem.clone().unwrap_or_default();
        Self::tell_broken(open.snapshot.dir.clone(), why.into(), window, cx);
    }

    pub fn open_last_good(&mut self, dir: String, window: &mut Window, cx: &mut Context<Self>) {
        self.ask::<ProjectOpenLastGood>(ProjectAt { dir }, window, cx);
    }

    pub fn open_or_reload(&mut self, dir: String, window: &mut Window, cx: &mut Context<Self>) {
        match self.is_open_at(&dir) {
            true => self.reload(window, cx),
            false => self.open_at(dir, window, cx),
        }
    }

    pub fn is_open_at(&self, dir: &str) -> bool {
        self.open
            .as_ref()
            .is_some_and(|open| open.snapshot.dir == dir)
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = call::<ProjectClose>(&self.client, Nothing {});
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(()) => this.take(None, cx),
                Err(refusal) => this.complain(&refusal, window, cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Kind::Undo, window, cx);
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Kind::Redo, window, cx);
    }

    /// Why there is nothing to undo, if so. Unknown while an edit is on its way.
    pub fn undo_reason(&self) -> Option<SharedString> {
        self.nothing_to_undo().filter(|_| !self.is_sending())
    }

    pub fn redo_reason(&self) -> Option<SharedString> {
        self.nothing_to_redo().filter(|_| !self.is_sending())
    }

    fn nothing_to_undo(&self) -> Option<SharedString> {
        let snapshot = &self.open.as_ref()?.snapshot;
        let stop = snapshot.undo_stop.clone();
        (!snapshot.can_undo).then(|| stop.map_or("Nothing to undo".into(), Into::into))
    }

    fn nothing_to_redo(&self) -> Option<SharedString> {
        let snapshot = &self.open.as_ref()?.snapshot;
        (!snapshot.can_redo).then(|| "Nothing to redo".into())
    }

    pub fn set_overlays_follow(&mut self, follow: bool) {
        self.overlays_follow = follow;
    }

    /// A plan with what goes along with it.
    fn settled(&self, plan: Plan) -> Plan {
        let board = self.kept_board();
        match board.filter(|_| plan.moves_footage && self.overlays_follow) {
            Some(board) => plan.with_overlays(&board),
            None => plan,
        }
    }

    fn with_marks(&self, plan: Plan) -> Plan {
        match self.kept_board() {
            Some(board) => plan.with_marks(&board),
            None => plan,
        }
    }

    /// Shows a plan without sending it.
    pub fn preview(&mut self, plan: Option<&Plan>, cx: &mut Context<Self>) {
        let board = self.kept_board();
        let draft = plan
            .zip(board)
            .map(|(plan, board)| match plan.moves_footage {
                true => Draft::new(&self.settled(plan.clone()), &board),
                false => Draft::new(plan, &board),
            });
        self.set_draft(draft, cx);
    }

    /// Shows words as they are typed, and holds the edit that they become.
    pub fn preview_typed(
        &mut self,
        shown: Option<&Plan>,
        typed: Option<Plan>,
        cx: &mut Context<Self>,
    ) {
        self.preview(shown, cx);
        self.typed = typed;
    }

    /// Another edit counts on the words that are being typed, so they are kept first.
    pub fn keep_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(typed) = self.typed.take() {
            self.edit(Ok(typed), window, cx);
        }
    }

    /// Shows another state of the project without changing it.
    pub fn show_other(&mut self, project: Option<Arc<Project>>, cx: &mut Context<Self>) {
        let draft = project.map(|project| {
            let timeline = Arc::new(Timeline::new(&project));
            Draft {
                board: Arc::new(Board::new(&timeline)),
                timeline: Some(timeline),
                version: None,
            }
        });
        self.set_draft(draft, cx);
    }

    /// Shows another state of the project in the viewer, while the timeline stays as it is.
    pub fn show_past(&mut self, project: &Arc<Project>, name: String, cx: &mut Context<Self>) {
        let past = Arc::new(Timeline::new(project));
        self.names.learn(&Board::new(&past));
        let draft = self.kept_board().map(|board| Draft {
            board,
            timeline: Some(past),
            version: Some(name.into()),
        });
        self.set_draft(draft, cx);
    }

    pub fn show_now(&mut self, cx: &mut Context<Self>) {
        self.set_draft(None, cx);
    }

    /// The earlier version that the viewer shows in place of the project.
    pub fn shown_version(&self) -> Option<SharedString> {
        self.draft.as_ref()?.version.clone()
    }

    /// Makes an earlier version the newest one. One undo takes it back.
    pub fn go_back_to(&mut self, revision: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.ask::<HistoryJump>(RevisionAt { revision }, window, cx);
    }

    fn set_draft(&mut self, draft: Option<Draft>, cx: &mut Context<Self>) {
        let is_drawn =
            |draft: &Option<Draft>| draft.as_ref().is_some_and(|it| it.timeline.is_some());
        let shows = is_drawn(&self.draft) || is_drawn(&draft);
        self.draft = draft;
        if shows {
            cx.emit(Drafted);
        }
        cx.notify();
    }

    /// Sends a plan, or says why it can't be made. It shows at once.
    pub fn edit(&mut self, planned: Planned, window: &mut Window, cx: &mut Context<Self>) {
        let plan = match planned {
            Ok(plan) => self.for_film(self.with_marks(self.settled(plan))),
            Err(reason) => Err(reason),
        };
        let plan = match plan {
            Ok(plan) => plan,
            Err(reason) => {
                self.preview(None, cx);
                Self::say(self.names.read_prose(&reason), window, cx);
                return;
            }
        };
        if plan.ops.is_empty() {
            self.preview(None, cx);
            return;
        }
        self.set_draft(None, cx);
        self.gap = None;
        self.send(plan.ops, plan.summary, window, cx);
        if !plan.select.is_empty() {
            self.selected = plan.select;
            self.cut = None;
        }
        if let Some(note) = plan.note {
            Self::say(note, window, cx);
        }
    }

    pub fn send(
        &mut self,
        ops: Vec<uncut_model::Op>,
        summary: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = Edit {
            ops,
            base_revision: None,
            summary: Some(summary),
        };
        self.send_edit(edit, window, cx);
    }

    fn send_edit(&mut self, mut edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        edit.base_revision = self.open.as_ref().map(|open| open.snapshot.revision);
        self.step(Kind::Edit(edit), window, cx);
    }

    /// Selects one item, with its group or those linked to it unless `solo`.
    pub fn select(&mut self, id: &str, how: Pick, solo: bool, cx: &mut Context<Self>) {
        let Some(board) = self.kept_board() else {
            return;
        };
        let group = board.desk().with_groups(&[id.to_string()]);
        let picked = match solo {
            true => vec![id.to_string()],
            false if group.len() > 1 => group,
            false => board.with_mates(id),
        };
        let was_in = self.selected.iter().any(|it| it == id);
        match how {
            Pick::Only => self.selected = picked,
            Pick::Toggle if was_in => self.selected.retain(|it| !picked.contains(it)),
            Pick::Toggle => self.add(picked),
            Pick::Range => {
                let range = range(&board, self.selected.first(), id, solo);
                self.add(range.unwrap_or(picked));
            }
        }
        (self.gap, self.cut) = (None, None);
        cx.notify();
    }

    fn add(&mut self, ids: Vec<Id>) {
        let new = ids.into_iter().filter(|id| !self.selected.contains(id));
        let new: Vec<Id> = new.collect();
        self.selected.extend(new);
    }

    pub fn set_selection(&mut self, ids: Vec<Id>, cx: &mut Context<Self>) {
        if self.selected != ids || self.gap.is_some() || self.cut.is_some() {
            self.selected = ids;
            (self.gap, self.cut) = (None, None);
            cx.notify();
        }
    }

    pub fn set_gap(&mut self, gap: Option<Gap>, cx: &mut Context<Self>) {
        self.selected.clear();
        (self.gap, self.cut) = (gap, None);
        cx.notify();
    }

    pub fn set_cut(&mut self, cut: Option<Id>, cx: &mut Context<Self>) {
        self.selected.clear();
        (self.gap, self.cut) = (None, cut);
        cx.notify();
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Only,
    Toggle,
    Range,
}

/// The items of one track from one to another.
fn range(board: &Board, from: Option<&Id>, to: &str, solo: bool) -> Option<Vec<Id>> {
    let (from, to) = (board.find(from?)?, board.find(to)?);
    if from.lane != to.lane {
        return None;
    }
    let (first, last) = (from.clip.min(to.clip), from.clip.max(to.clip));
    let clips = &board.lanes[from.lane].clips[first..=last];
    let mut ids: Vec<Id> = Vec::new();
    for clip in clips {
        let picked = match solo {
            true => vec![clip.id().to_string()],
            false => board.with_mates(clip.id()),
        };
        for id in picked {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    Some(ids)
}
