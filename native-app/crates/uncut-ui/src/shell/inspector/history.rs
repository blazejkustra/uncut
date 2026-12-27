//! The History tab: every version of the project, who made it and when. A click shows a version in
//! the viewer, and Restore makes it the newest one.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Role,
    ScrollHandle, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use jiff::ZonedDateTime;
use tokio::sync::mpsc;
use uncut_protocol::{
    HistoryEntry, HistoryPreview, HistoryState, HistorySubscribe, Nothing, PastProject, Refusal,
    RevisionAt, RevisionAuthor, RevisionKind, Subscription, call, subscribe,
};

use crate::agent::{Order, Turn, UndoState};
use crate::desk::Models;
use crate::parts::{Button, Look as _, Notice, Scrollbar, nothing, ring, words};
use crate::session::{Drafted, Edited, Session, Switched};
use crate::theme;
use crate::when::at_time;

pub struct History {
    models: Models,
    state: Option<HistoryState>,
    chosen: Option<u64>,
    shows_past: bool,
    problem: Option<SharedString>,
    scroll: ScrollHandle,
    _updates: Subscription,
}

impl History {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        let (send, mut receive) = mpsc::unbounded_channel();
        let client = models.session.read(cx).client.clone();
        let updates = subscribe::<HistorySubscribe>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn(async move |this, cx| {
            while let Some(update) = receive.recv().await {
                if this.update(cx, |this, cx| this.take(update, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.observe(&models.talk, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&models.session, |this, _, _: &Edited, cx| this.settle(cx))
            .detach();
        cx.subscribe(&models.session, |this, _, _: &Switched, cx| this.settle(cx))
            .detach();
        cx.subscribe(&models.session, |this, _, _: &Drafted, cx| this.follow(cx))
            .detach();
        cx.on_release(|this, cx| {
            if this.chosen.is_some() {
                let session = this.models.session.clone();
                session.update(cx, Session::show_now);
            }
        })
        .detach();
        Self {
            models,
            state: None,
            chosen: None,
            shows_past: false,
            problem: None,
            scroll: ScrollHandle::new(),
            _updates: updates,
        }
    }

    fn take(&mut self, update: Result<Option<HistoryState>, Refusal>, cx: &mut Context<Self>) {
        match update {
            Ok(state) => self.state = state,
            Err(refusal) => self.problem = Some(refusal.message.into()),
        }
        cx.notify();
    }

    /// The project changed, and with it what a version was compared to.
    fn settle(&mut self, cx: &mut Context<Self>) {
        self.chosen = None;
        self.problem = None;
        cx.notify();
    }

    /// The viewer went back to the project from the version that is open here.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let was_past = self.shows_past;
        self.shows_past = self.models.session.read(cx).shown_version().is_some();
        if was_past && !self.shows_past {
            self.settle(cx);
        }
    }

    /// The newest version whose change is in the project.
    fn now(&self) -> Option<u64> {
        let entries = &self.state.as_ref()?.entries;
        let now = entries.iter().find(|entry| entry.current);
        now.map(|entry| entry.revision)
    }

    fn pick(&mut self, revision: u64, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = (self.chosen != Some(revision)).then_some(revision);
        self.chosen = chosen;
        self.problem = None;
        let session = self.models.session.clone();
        match chosen.filter(|chosen| Some(*chosen) != self.now()) {
            Some(revision) => self.show(revision, window, cx),
            None => session.update(cx, Session::show_now),
        }
        cx.notify();
    }

    fn show(&self, revision: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.models.transport.read(cx).pause();
        let client = self.models.session.read(cx).client.clone();
        let asked = call::<HistoryPreview>(&client, RevisionAt { revision });
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| {
                if this.chosen == Some(revision) {
                    this.show_past(revision, answer, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn show_past(
        &mut self,
        revision: u64,
        answer: Result<PastProject, Refusal>,
        cx: &mut Context<Self>,
    ) {
        let name = self.name_of(revision, cx);
        match answer {
            Ok(past) => self.models.session.update(cx, |session, cx| {
                session.show_past(&past.project, name, cx);
            }),
            Err(refusal) => self.problem = Some(refusal.message.into()),
        }
        cx.notify();
    }

    fn name_of(&self, revision: u64, cx: &Context<Self>) -> String {
        let mut entries = self.state.iter().flat_map(|state| &state.entries);
        let Some(entry) = entries.find(|entry| entry.revision == revision) else {
            return "Earlier version".to_string();
        };
        let label = self.models.session.read(cx).in_words(&entry.label);
        match at_time(&entry.at, &ZonedDateTime::now()) {
            Some(when) => format!("Version of {when}: {label}"),
            None => format!("Version: {label}"),
        }
    }

    fn restore(&self, revision: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.models.session.update(cx, |session, cx| {
            session.go_back_to(revision, window, cx);
        });
    }

    fn row(&self, entry: &HistoryEntry, now: Option<u64>, cx: &mut Context<Self>) -> AnyElement {
        let revision = entry.revision;
        let is_open = self.chosen == Some(revision);
        let is_now = now == Some(revision);
        let when = match is_now {
            true => "Now".to_string(),
            false => at_time(&entry.at, &ZonedDateTime::now()).unwrap_or_default(),
        };
        let who = match entry.current {
            true => who_made(entry).to_string(),
            false => format!("{}, not in the project now", who_made(entry)),
        };
        let label = self.models.session.read(cx).in_words(&entry.label);
        let name = format!("{label}, {who}, {when}");
        let line = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                words(label, theme::BODY, theme::TEXT)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(!entry.current, |label| label.line_through()),
            )
            .child(
                words(when, theme::SMALL, theme::TEXT_3)
                    .figures()
                    .flex_none(),
            );
        div()
            .id(("version", revision))
            .role(Role::Button)
            .aria_label(name)
            .aria_expanded(is_open)
            .tab_index(0)
            .mx(px(6.0))
            .px(px(8.0))
            .py(px(6.0))
            .rounded(theme::RADIUS_ROW)
            .cursor_pointer()
            .focus_visible(ring)
            .hover(|style| style.bg(theme::HOVER))
            .when(is_open, |row| row.bg(theme::RAISED))
            .when(!entry.current, |row| row.opacity(0.6))
            .on_click(cx.listener(move |this, _, window, cx| this.pick(revision, window, cx)))
            .child(line)
            .child(words(who, theme::SMALL, theme::TEXT_3))
            .when(is_open, |row| row.child(self.details(entry, is_now, cx)))
            .into_any_element()
    }

    fn details(&self, entry: &HistoryEntry, is_now: bool, cx: &mut Context<Self>) -> AnyElement {
        let revision = entry.revision;
        let session = self.models.session.read(cx);
        let mut lines: Vec<_> = entry
            .lines
            .iter()
            .map(|line| session.in_words(line))
            .collect();
        lines.dedup();
        let lines = lines
            .into_iter()
            .map(|line| words(line, theme::SMALL, theme::TEXT_2).whitespace_normal());
        let restore = Button::secondary("restore", "Restore this version")
            .disabled(is_now.then_some("This is the project as it is now"))
            .on_press(cx.listener(move |this, _, window, cx| {
                this.restore(revision, window, cx);
            }));
        div()
            .pt(px(6.0))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.0))
            .children(lines)
            .child(div().pt(px(4.0)).pb(px(2.0)).child(restore))
            .into_any_element()
    }

    fn list(&self, state: &HistoryState, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let now = self.now();
        let mut rows = Vec::new();
        let mut turn = None;
        for entry in &state.entries {
            if entry.turn_id.is_some() && entry.turn_id != turn {
                rows.extend(self.heading(entry, cx));
            }
            turn.clone_from(&entry.turn_id);
            rows.push(self.row(entry, now, cx));
        }
        let older = state.total.saturating_sub(state.entries.len());
        if older > 0 {
            rows.push(small(format!("{older} older changes aren't listed.")));
        }
        rows
    }

    /// What the user had asked for, over the edits of a turn.
    fn heading(&self, entry: &HistoryEntry, cx: &Context<Self>) -> Option<AnyElement> {
        let state = self.models.talk.read(cx).state();
        let mut turns = state.turns.iter().rev();
        let turn = turns.find(|turn| Some(&turn.id) == entry.turn_id.as_ref())?;
        let prompt = words(turn.prompt.clone(), theme::SMALL, theme::TEXT_2)
            .flex_1()
            .min_w_0()
            .truncate();
        let change = turn.change.as_ref();
        let back = change.map(|change| self.undo_button(entry.revision, turn, &change.undo, cx));
        let heading = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .pl(px(14.0))
            .pr(px(6.0))
            .pt(px(6.0))
            .child(prompt)
            .children(back);
        Some(heading.into_any_element())
    }

    fn undo_button(
        &self,
        revision: u64,
        turn: &Turn,
        undo: &UndoState,
        cx: &Context<Self>,
    ) -> Button {
        let name = if undo.is_undone() {
            "Redo turn"
        } else {
            "Undo turn"
        };
        let why = match undo {
            UndoState::Blocked(why) | UndoState::RedoBlocked(why) | UndoState::Gone(why) => {
                Some(self.models.session.read(cx).in_words(why))
            }
            UndoState::Available | UndoState::Undone => None,
        };
        let order = match undo.is_undone() {
            true => Order::RedoTurn {
                turn: turn.id.clone(),
            },
            false => Order::UndoTurn {
                turn: turn.id.clone(),
                with_later: false,
            },
        };
        let talk = self.models.talk.clone();
        Button::quiet(("undo-turn", revision as usize), name)
            .named(format!("{name}, {}", turn.prompt))
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .disabled(why)
            .on_press(move |_, _, cx| talk.read(cx).order(order.clone()))
    }
}

fn who_made(entry: &HistoryEntry) -> &'static str {
    let is_start = entry.kind == RevisionKind::Initial;
    match entry.author {
        RevisionAuthor::Import if is_start => "project.json",
        RevisionAuthor::User | RevisionAuthor::Import => "You",
        RevisionAuthor::Agent => "Agent",
        RevisionAuthor::External => "Outside Uncut",
    }
}

fn small(text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    words(text.clone(), theme::SMALL, theme::TEXT_3)
        .id(text.clone())
        .role(Role::Status)
        .aria_label(text)
        .whitespace_normal()
        .px(px(14.0))
        .py(px(6.0))
        .into_any_element()
}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.take();
        let rows = match &state {
            Some(state) => self.list(state, cx),
            None => vec![nothing("No versions yet", "Every edit becomes one.").into_any_element()],
        };
        let saved = state.as_ref().and_then(|state| state.problem.clone());
        self.state = state;
        let problems = saved.map(SharedString::from).into_iter();
        let problems = problems
            .chain(self.problem.clone())
            .enumerate()
            .map(|(at, why)| {
                let notice = Notice::new(("history-problem", at), why);
                div().px(px(14.0)).py(px(6.0)).child(notice)
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .children(problems)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("history")
                            .role(Role::List)
                            .aria_label("History")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .pb(px(12.0))
                            .children(rows),
                    )
                    .child(Scrollbar::new("history-scrollbar", &self.scroll)),
            )
    }
}
