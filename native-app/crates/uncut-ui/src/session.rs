//! The open project as a window sees it: the newest snapshot, what is selected in it, and the
//! edits on their way.

use std::sync::Arc;

use gpui::{Context, SharedString, Window};
use tokio::sync::mpsc;
use uncut_core::Timeline;
use uncut_model::{Id, Project};
use uncut_protocol::{
    CanvasSize, Client, Edit, Method, NewProject, Nothing, ProjectAt, ProjectClose, ProjectCreate,
    ProjectEdit, ProjectOpen, ProjectRedo, ProjectSnapshot, ProjectSubscribe, ProjectUndo, Refusal,
    Subscription, call, subscribe,
};

use crate::parts::{Popups, Toast};
use crate::timeline::board::{Board, Gap};
use crate::timeline::plan::{Plan, Planned};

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
    pub is_busy: bool,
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
        }
    }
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
            is_busy: false,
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

    fn take(&mut self, snapshot: Option<ProjectSnapshot>, cx: &mut Context<Self>) {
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
            return;
        }
        let timeline = Arc::new(Timeline::new(&snapshot.project));
        let board = Arc::new(Board::new(&timeline));
        self.selected.retain(|id| board.find(id).is_some());
        self.gap = self
            .gap
            .take()
            .and_then(|gap| board.gap_before(&gap.track, &gap.next));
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

    fn forget_selection(&mut self) {
        self.selected.clear();
        self.gap = None;
        self.draft = None;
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
        let answer = call::<M>(&self.client, input);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                match answer {
                    Ok(snapshot) => this.take(Some(snapshot), cx),
                    Err(refusal) => {
                        this.set_draft(None, cx);
                        Self::complain(&refusal, window, cx);
                        cx.notify();
                    }
                }
            })
            .ok();
        })
        .detach();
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
        self.ask::<ProjectCreate>(project, window, cx);
    }

    pub fn open_at(&mut self, dir: String, window: &mut Window, cx: &mut Context<Self>) {
        self.is_busy = true;
        self.ask::<ProjectOpen>(ProjectAt { dir }, window, cx);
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
        match self.undo_reason() {
            Some(reason) => Self::say(reason, window, cx),
            None => self.ask::<ProjectUndo>(Nothing {}, window, cx),
        }
    }

    pub fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.redo_reason() {
            Some(reason) => Self::say(reason, window, cx),
            None => self.ask::<ProjectRedo>(Nothing {}, window, cx),
        }
    }

    /// Why there is nothing to undo, if so.
    pub fn undo_reason(&self) -> Option<SharedString> {
        let snapshot = &self.open.as_ref()?.snapshot;
        let stop = snapshot.undo_stop.clone();
        (!snapshot.can_undo).then(|| stop.map_or("Nothing to undo".into(), Into::into))
    }

    pub fn redo_reason(&self) -> Option<SharedString> {
        let snapshot = &self.open.as_ref()?.snapshot;
        (!snapshot.can_redo).then(|| "Nothing to redo".into())
    }

    /// Shows a plan without sending it.
    pub fn preview(&mut self, plan: Option<&Plan>, cx: &mut Context<Self>) {
        let board = self.kept_board();
        let draft = plan
            .zip(board)
            .map(|(plan, board)| Draft::new(plan, &board));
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
            Ok(plan) => plan,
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
        self.preview(Some(&plan), cx);
        if !plan.select.is_empty() {
            self.selected = plan.select;
        }
        self.gap = None;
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
            base_revision: self.open.as_ref().map(|open| open.snapshot.revision),
            summary: Some(summary),
        };
        self.ask::<ProjectEdit>(edit, window, cx);
    }

    /// Selects one item, with those linked to it unless `solo`.
    pub fn select(&mut self, id: &str, how: Pick, solo: bool, cx: &mut Context<Self>) {
        let Some(board) = self.kept_board() else {
            return;
        };
        let picked = match solo {
            true => vec![id.to_string()],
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
        self.gap = None;
        cx.notify();
    }

    fn add(&mut self, ids: Vec<Id>) {
        let new = ids.into_iter().filter(|id| !self.selected.contains(id));
        let new: Vec<Id> = new.collect();
        self.selected.extend(new);
    }

    pub fn set_selection(&mut self, ids: Vec<Id>, cx: &mut Context<Self>) {
        if self.selected != ids || self.gap.is_some() {
            self.selected = ids;
            self.gap = None;
            cx.notify();
        }
    }

    pub fn set_gap(&mut self, gap: Option<Gap>, cx: &mut Context<Self>) {
        self.selected.clear();
        self.gap = gap;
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
