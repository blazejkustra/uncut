//! The open project as a window sees it: the newest snapshot, what is selected in it, and the
//! edits on their way.

use std::collections::VecDeque;
use std::sync::Arc;

use gpui::{Context, SharedString, Window};
use tokio::sync::mpsc;
use uncut_core::Timeline;
use uncut_model::{Id, Project};
use uncut_protocol::{
    CanvasSize, Client, CopyFor, Edit, HistoryJump, Method, NewProject, Nothing, ProjectAt,
    ProjectClose, ProjectCopy, ProjectCreate, ProjectEdit, ProjectOpen, ProjectRedo, ProjectReload,
    ProjectSnapshot, ProjectSubscribe, ProjectUndo, Refusal, RevisionAt, Subscription, call,
    subscribe,
};

use crate::names::Names;
use crate::parts::{Popups, Toast};
use crate::timeline::board::{Board, Gap};
use crate::timeline::plan::{Plan, Planned, resize_canvas};

pub struct Open {
    pub snapshot: ProjectSnapshot,
    pub timeline: Arc<Timeline>,
    pub board: Arc<Board>,
}

struct Draft {
    board: Arc<Board>,
    /// None when only the lanes show it.
    timeline: Option<Arc<Timeline>>,
}

pub struct Session {
    pub client: Arc<dyn Client>,
    open: Option<Open>,
    /// The project with a drag or a sent edit already in it.
    draft: Option<Draft>,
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
    /// What the user did after an edit that has no answer yet, oldest first.
    waiting: VecDeque<Step>,
    _updates: Subscription,
}

impl Draft {
    /// An edit on its way to the service, as it will be.
    fn sent(plan: &Plan, board: &Board) -> Self {
        let Some(timeline) = plan.made(board).map(Arc::new) else {
            return Self::new(plan, board);
        };
        Self {
            board: Arc::new(Board::new(&timeline)),
            timeline: Some(timeline),
        }
    }

    fn new(plan: &Plan, board: &Board) -> Self {
        let timeline = plan.changed(board).map(Arc::new);
        let board = match &timeline {
            Some(timeline) => Board::new(timeline),
            None => plan.preview(board),
        };
        Self {
            board: Arc::new(board),
            timeline,
        }
    }
}

enum Step {
    Undo,
    Redo,
    Edit(Edit),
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

/// A refusal that is about the file and says nothing against the edit.
fn is_about_the_file(refusal: &Refusal) -> bool {
    matches!(refusal.reason.as_str(), "io" | "changed-on-disk")
}

/// The open project became another one, or none.
pub struct Switched;
/// A draft came, changed or went, and the picture with it.
pub struct Drafted;
/// The project changed: the player needs the new timeline.
pub struct Edited;

impl gpui::EventEmitter<Switched> for Session {}
impl gpui::EventEmitter<Edited> for Session {}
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
                    Ok(snapshot) => this.take(snapshot, cx),
                    Err(refusal) => Self::complain(&refusal, window, cx),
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
            waiting: VecDeque::new(),
            _updates: updates,
        }
    }

    pub fn open(&self) -> Option<&Open> {
        self.open.as_ref()
    }

    /// What to draw: the draft while there is one.
    pub fn board(&self) -> Option<Arc<Board>> {
        let kept = self.open.as_ref().map(|open| &open.board);
        let draft = self.draft.as_ref().map(|draft| &draft.board);
        draft.or(kept).cloned()
    }

    /// What to play: the draft while there is one.
    pub fn timeline(&self) -> Option<Arc<Timeline>> {
        let draft = self.draft.as_ref().and_then(|draft| draft.timeline.clone());
        draft.or_else(|| Some(self.open.as_ref()?.timeline.clone()))
    }

    /// What edits are planned on.
    pub fn kept_board(&self) -> Option<Arc<Board>> {
        self.open.as_ref().map(|open| open.board.clone())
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

    pub fn take(&mut self, snapshot: Option<ProjectSnapshot>, cx: &mut Context<Self>) {
        let before = self.open.as_ref().map(|open| &open.snapshot);
        let is_same = |next: &ProjectSnapshot| before.is_some_and(|it| it.dir == next.dir);
        let Some(snapshot) = snapshot else {
            if self.open.take().is_some() {
                self.forget_selection();
                cx.emit(Switched);
                cx.notify();
            }
            return;
        };
        let same = is_same(&snapshot);
        if same && before.is_some_and(|it| it.revision >= snapshot.revision) {
            self.take_file_problem(snapshot, cx);
            return;
        }
        self.unsaved = None;
        let timeline = Arc::new(Timeline::new(&snapshot.project));
        let board = Arc::new(Board::new(&timeline));
        if !same {
            self.names = Names::default();
        }
        self.names.learn(&board);
        self.selected.retain(|id| board.find(id).is_some());
        self.gap = self
            .gap
            .take()
            .and_then(|gap| board.gap_before(&gap.track, &gap.next));
        self.cut = self.cut.take().filter(|cut| {
            let cuts = board.desk().cuts();
            cuts.iter().any(|it| it.item == *cut)
        });
        self.draft = None;
        self.open = Some(Open {
            snapshot,
            timeline,
            board,
        });
        if same {
            cx.emit(Edited);
        } else {
            self.forget_selection();
            cx.emit(Switched);
        }
        cx.notify();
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
        self.draft.is_some()
    }

    pub fn is_lost(&self, dir: &str) -> bool {
        self.lost.iter().any(|it| it == dir)
    }

    fn forget_selection(&mut self) {
        self.selected.clear();
        (self.gap, self.cut) = (None, None);
        self.draft = None;
        self.unsaved = None;
        self.waiting.clear();
    }

    fn complain(refusal: &Refusal, window: &mut Window, cx: &mut Context<Self>) {
        let text = refusal.message.clone();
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
        self.ask_or::<M>(input, |_, _, _| {}, window, cx);
    }

    /// Asks, and does something more with a refusal than to say it.
    fn ask_or<M>(
        &mut self,
        input: M::Input,
        refused: impl FnOnce(&mut Self, &Refusal, &mut Context<Self>) + 'static,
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
                match answer {
                    Ok(snapshot) => this.take(Some(snapshot), cx),
                    Err(refusal) => {
                        this.set_draft(None, cx);
                        refused(this, &refusal, cx);
                        Self::complain(&refusal, window, cx);
                    }
                }
                this.go_on(window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Takes the steps that waited for an answer, until one of them asks for another.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while self.asked == 0 {
            match self.waiting.pop_front() {
                Some(step) => self.take_step(step, window, cx),
                None => break,
            }
        }
    }

    fn in_turn(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_sending() {
            self.waiting.push_back(step);
        } else {
            self.take_step(step, window, cx);
        }
    }

    fn take_step(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        match step {
            Step::Undo => match self.undo_reason() {
                Some(reason) => Self::say(reason, window, cx),
                None => self.ask::<ProjectUndo>(Nothing {}, window, cx),
            },
            Step::Redo => match self.redo_reason() {
                Some(reason) => Self::say(reason, window, cx),
                None => self.ask::<ProjectRedo>(Nothing {}, window, cx),
            },
            Step::Edit(edit) => self.ask_edit(edit, window, cx),
        }
    }

    /// The first undo that waits was meant for an edit that was refused.
    fn drop_undo(&mut self) {
        let undo = self.waiting.iter().position(|it| matches!(it, Step::Undo));
        undo.and_then(|at| self.waiting.remove(at));
    }

    pub fn create(
        &mut self,
        parent_dir: String,
        name: String,
        canvas: CanvasSize,
        match_first_clip: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = NewProject {
            parent_dir,
            name,
            canvas: Some(canvas),
            match_first_clip: Some(match_first_clip),
        };
        self.begins = true;
        self.ask::<ProjectCreate>(project, window, cx);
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
                        let plan = resize_canvas(&board.project, size, keeps_places);
                        this.edit(Ok(plan), window, cx);
                    }
                }
                Err(refusal) => Self::complain(&refusal, window, cx),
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
        let refused = move |this: &mut Self, refusal: &Refusal, _: &mut Context<Self>| {
            if refusal.reason == "missing" {
                this.lost.push(wanted);
            }
        };
        self.ask_or::<ProjectOpen>(ProjectAt { dir }, refused, window, cx);
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = call::<ProjectClose>(&self.client, Nothing {});
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(()) => this.take(None, cx),
                Err(refusal) => Self::complain(&refusal, window, cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_turn(Step::Undo, window, cx);
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_turn(Step::Redo, window, cx);
    }

    /// Why there is nothing to undo, if so. Unknown while an edit is on its way.
    pub fn undo_reason(&self) -> Option<SharedString> {
        if self.is_sending() {
            return None;
        }
        let snapshot = &self.open.as_ref()?.snapshot;
        let stop = snapshot.undo_stop.clone();
        (!snapshot.can_undo).then(|| stop.map_or("Nothing to undo".into(), Into::into))
    }

    pub fn redo_reason(&self) -> Option<SharedString> {
        if self.is_sending() {
            return None;
        }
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

    /// Shows another state of the project without changing it.
    pub fn show_other(&mut self, project: Option<Arc<Project>>, cx: &mut Context<Self>) {
        let draft = project.map(|project| {
            let timeline = Arc::new(Timeline::new(&project));
            Draft {
                board: Arc::new(Board::new(&timeline)),
                timeline: Some(timeline),
            }
        });
        self.set_draft(draft, cx);
    }

    /// Shows another state of the project in the viewer, while the timeline stays as it is.
    pub fn show_past(&mut self, project: Option<&Arc<Project>>, cx: &mut Context<Self>) {
        let past = project.map(|project| Arc::new(Timeline::new(project)));
        if let Some(past) = &past {
            self.names.learn(&Board::new(past));
        }
        let draft = past.zip(self.kept_board()).map(|(past, board)| Draft {
            board,
            timeline: Some(past),
        });
        self.set_draft(draft, cx);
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

    /// Sends a plan, or says why it can't be made. The draft shows it until the answer is here.
    pub fn edit(&mut self, planned: Planned, window: &mut Window, cx: &mut Context<Self>) {
        let plan = match planned {
            Ok(plan) => self.with_marks(self.settled(plan)),
            Err(reason) => {
                self.preview(None, cx);
                Self::say(reason, window, cx);
                return;
            }
        };
        if plan.ops.is_empty() {
            self.preview(None, cx);
            return;
        }
        let sent = self.kept_board().map(|board| Draft::sent(&plan, &board));
        self.set_draft(sent, cx);
        if !plan.select.is_empty() {
            self.selected = plan.select;
            self.cut = None;
        }
        self.gap = None;
        if let Some(note) = plan.note {
            Self::say(note, window, cx);
        }
        self.send(plan.ops, plan.summary, window, cx);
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
        if self.waiting.is_empty() {
            self.ask_edit(edit, window, cx);
        } else {
            self.waiting.push_back(Step::Edit(edit));
        }
    }

    fn ask_edit(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let kept = edit.clone();
        let refused = move |this: &mut Self, refusal: &Refusal, _: &mut Context<Self>| {
            this.drop_undo();
            if is_about_the_file(refusal) {
                let why = refusal.message.clone().into();
                this.unsaved = Some(Unsaved { edit: kept, why });
            }
        };
        self.ask_or::<ProjectEdit>(edit, refused, window, cx);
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
                let range = range(&board, self.selected.first(), id);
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
fn range(board: &Board, from: Option<&Id>, to: &str) -> Option<Vec<Id>> {
    let (from, to) = (board.find(from?)?, board.find(to)?);
    if from.lane != to.lane {
        return None;
    }
    let (first, last) = (from.clip.min(to.clip), from.clip.max(to.clip));
    let clips = &board.lanes[from.lane].clips[first..=last];
    let mut ids: Vec<Id> = Vec::new();
    for clip in clips {
        for id in board.with_mates(clip.id()) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    Some(ids)
}
