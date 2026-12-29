//! What an agent points the user at: a panel opens, and a pill over the picture leads to the
//! stretch it changed. After the turn it names all that the turn changed, for a while. Only with Follow agent on, and nobody at work, does the playhead go there by
//! itself.

use std::time::{Duration, Instant};

use gpui::{
    Context, DispatchPhase, InteractiveElement as _, IntoElement, MouseDownEvent, MouseUpEvent,
    ParentElement as _, Render, Role, ScrollEvent, StatefulInteractiveElement as _, Styled as _,
    Task, Window, canvas, div, px,
};
use uncut_model::Id;
use uncut_protocol::agent::UiPanel;

use crate::agent::{AgentState, Reach, Showing, TurnStatus};
use crate::assets::Icon;
use crate::desk::{Models, Section};
use crate::layout::Panel;
use crate::menus::{Ask, ask_panel, open_library, open_panel, seek_in_film};
use crate::number::clock;
use crate::parts::{Button, Look as _};
use crate::shell::is_typing;
use crate::theme;
use crate::timeline::board::Board;

/// The user is at work for this long after a key, a press or a turn of the wheel.
const AT_WORK_FOR: Duration = Duration::from_secs(3);
const HIGH: f32 = 30.0;

struct Change {
    agent: String,
    item: Option<Id>,
    reach: Reach,
    /// The turn is over, and this is the project it left. The next edit takes the pill away.
    left_at: Option<u64>,
}

/// The turn that pointed at something last, while it runs.
struct Pointing {
    turn: String,
    agent: String,
    /// Where the user or the playhead went.
    went_to: Option<Reach>,
}

pub struct AgentChange {
    models: Models,
    project: Option<String>,
    /// The last one this window took.
    known: Option<String>,
    /// It is about a project newer than the one that is here.
    waiting: Option<Showing>,
    pointing: Option<Pointing>,
    /// Of a turn that is over, whose last edit may not be here yet.
    whole: Option<Change>,
    shown: Option<Change>,
    leaves: Option<Task<()>>,
    touched: Option<Instant>,
    is_held: bool,
}

impl AgentChange {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_in(&models.talk, window, |this, _, window, cx| {
            this.hear(window, cx);
        })
        .detach();
        cx.observe_in(&models.session, window, |this, _, window, cx| {
            this.take(window, cx);
            this.take_whole(cx);
            this.make_way(cx);
        })
        .detach();
        cx.observe_keystrokes(|this, _, _, _| this.touched = Some(Instant::now()))
            .detach();
        Self {
            models,
            project: None,
            known: None,
            waiting: None,
            pointing: None,
            whole: None,
            shown: None,
            leaves: None,
            touched: None,
            is_held: false,
        }
    }

    /// What the first state of a project points at is from before this window looked.
    fn hear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.models.talk.read(cx).state().clone();
        let id = state.showing.as_ref().map(|it| &it.id);
        if self.project != state.project {
            self.project.clone_from(&state.project);
            self.known = id.cloned();
            self.waiting = None;
            self.pointing = None;
            self.whole = None;
            self.dismiss(cx);
        } else if id.is_some() && id != self.known.as_ref() {
            self.known = id.cloned();
            self.waiting.clone_from(&state.showing);
            self.pointing = state.showing.as_ref().map(|it| Pointing {
                turn: it.turn.clone(),
                agent: it.agent.clone(),
                went_to: None,
            });
            self.take(window, cx);
        }
        let is_over = |it: &mut Pointing| {
            let mut turns = state.turns.iter().rev();
            let turn = turns.find(|turn| turn.id == it.turn);
            turn.is_some_and(|turn| turn.status != TurnStatus::Running)
        };
        if let Some(over) = self.pointing.take_if(is_over) {
            self.sum_up(over, &state, cx);
        }
    }

    fn sum_up(&mut self, over: Pointing, state: &AgentState, cx: &mut Context<Self>) {
        let mut agents = state.agents.iter();
        let agent = agents.find(|it| it.id == over.agent);
        let left_at = agent.and_then(|it| it.hand.revisions.last().copied());
        let project = state.project.clone();
        let reach = self.models.talk.read(cx).reach(over.turn, cx);
        cx.spawn(async move |this, cx| {
            let reach = reach.await;
            this.update(cx, |this, cx| {
                if this.project != project || this.pointing.is_some() {
                    return;
                }
                let is_new = |it: &Reach| Some(*it) != over.went_to;
                this.whole = reach.filter(is_new).map(|reach| Change {
                    agent: over.agent,
                    item: None,
                    reach,
                    left_at,
                });
                this.leave_later(cx);
                this.take_whole(cx);
            })
            .ok();
        })
        .detach();
    }

    fn take_whole(&mut self, cx: &mut Context<Self>) {
        let revision = self.revision(cx);
        let is_here = |it: &mut Change| revision >= it.left_at;
        if let Some(whole) = self.whole.take_if(is_here) {
            self.shown = Some(whole);
            self.leave_later(cx);
            cx.notify();
        }
    }

    fn revision(&self, cx: &Context<Self>) -> Option<u64> {
        let open = self.models.session.read(cx).open();
        open.map(|open| open.snapshot.revision)
    }

    /// The project went on since the turn.
    fn make_way(&mut self, cx: &mut Context<Self>) {
        let left_at = self.shown.as_ref().and_then(|it| it.left_at);
        if left_at.is_some() && self.revision(cx) > left_at {
            self.dismiss(cx);
        }
    }

    fn leave_later(&mut self, cx: &mut Context<Self>) {
        self.leaves = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(theme::TOAST_MOST).await;
            this.update(cx, Self::dismiss).ok();
        }));
    }

    /// It stays as long as the pointer is on it.
    fn hover(&mut self, is_over: bool, cx: &mut Context<Self>) {
        match is_over {
            true => self.leaves = None,
            false if self.pointing.is_none() => self.leave_later(cx),
            false => {}
        }
    }

    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.models.session.read(cx);
        let Some(open) = session.open() else { return };
        let is_here = |it: &mut Showing| open.snapshot.revision >= it.revision;
        let board = open.board().clone();
        let Some(showing) = self.waiting.take_if(is_here) else {
            return;
        };
        if let Some(panel) = showing.panel {
            self.open(panel, &showing.agent, window, cx);
        }
        let Some((from, to)) = stretch(&board, showing.frame, showing.item.as_deref()) else {
            return;
        };
        self.leaves = None;
        self.shown = Some(Change {
            agent: showing.agent,
            item: showing.item,
            reach: Reach::Stretch(from, to),
            left_at: None,
        });
        if self.models.talk.read(cx).follows && self.is_idle(window, cx) {
            self.go(cx);
        }
        cx.notify();
    }

    fn open(&self, panel: UiPanel, agent: &str, window: &mut Window, cx: &mut Context<Self>) {
        let models = &self.models;
        match panel {
            UiPanel::Media => open_library(Section::Media, models, window, cx),
            UiPanel::Text => open_library(Section::Titles, models, window, cx),
            UiPanel::Elements => open_library(Section::Effects, models, window, cx),
            UiPanel::Audio => open_library(Section::Sound, models, window, cx),
            UiPanel::Inspector | UiPanel::Checks => {
                open_panel(Panel::Inspector, models, window, cx);
                let shows_checks = panel == UiPanel::Checks;
                ask_panel(Ask::Inspect { shows_checks }, models, cx);
            }
            UiPanel::Agent => ask_panel(Ask::ShowWork(agent.to_string()), models, cx),
        }
    }

    /// Nothing the user does would be lost or disturbed by a jump.
    fn is_idle(&self, window: &Window, cx: &Context<Self>) -> bool {
        let transport = self.models.transport.read(cx);
        let session = self.models.session.read(cx);
        let is_at_work = self.is_held || self.touched.is_some_and(|it| it.elapsed() < AT_WORK_FOR);
        let types_a_value = is_typing(window) && !writes_message(window);
        !is_at_work
            && !types_a_value
            && !transport.runs()
            && transport.source().is_none()
            && !session.is_drafting()
            && !self.models.popups.read(cx).is_open()
            && !self.models.slip.read(cx).is_open()
            && self.models.desk.read(cx).compared.is_none()
    }

    fn go(&mut self, cx: &mut Context<Self>) {
        let Some(change) = self.shown.take() else {
            return;
        };
        if let Some(pointing) = &mut self.pointing {
            pointing.went_to = Some(change.reach);
        }
        seek_in_film(&self.models, change.reach.start(), cx);
        self.models.session.update(cx, |session, cx| {
            let board = session.kept_board();
            let item = change
                .item
                .filter(|id| board.is_some_and(|board| board.find(id).is_some()));
            if let Some(item) = item {
                session.set_selection(vec![item], cx);
            }
        });
        cx.notify();
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.shown.take().is_some() {
            cx.notify();
        }
    }

    fn pill(&self, change: &Change, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let fps = self.models.transport.read(cx).fps();
        let agents = &self.models.talk.read(cx).state().agents;
        let place = agents.iter().position(|it| it.id == change.agent);
        let ink = place.map_or(theme::DISABLED, theme::agent);
        let text = told(change.reach, fps);
        let go = Button::quiet("agent-change", text.clone())
            .named(format!("{text}. Go there"))
            .height(theme::DENSE)
            .on_press(cx.listener(|this, _, _, cx| this.go(cx)));
        let close = Button::icon("agent-change-close", Icon::Close, "Dismiss")
            .height(theme::DENSE)
            .icon_size(12.0)
            .on_press(cx.listener(|this, _, _, cx| {
                this.pointing = None;
                this.dismiss(cx);
            }));
        let dot = div().size(px(7.0)).flex_none().rounded_full().bg(ink);
        div()
            .id("agent-change-pill")
            .role(Role::Group)
            .aria_label("What the agent changed")
            .occlude()
            .on_hover(cx.listener(|this, is_over: &bool, _, cx| this.hover(*is_over, cx)))
            .popover()
            .flex()
            .items_center()
            .h(px(HIGH))
            .pl(px(10.0))
            .pr(px(3.0))
            .rounded(px(HIGH / 2.0))
            .child(dot)
            .child(go)
            .child(close)
    }

    /// Hears everything that is done with the mouse in the window.
    fn ear(cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let (pressed, let_go, scrolled) = (this.clone(), this.clone(), this);
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        pressed.update(cx, |this, _| this.touch(true)).ok();
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let_go.update(cx, |this, _| this.touch(false)).ok();
                    }
                });
                window.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture {
                        let touch =
                            |this: &mut Self, _: &mut Context<Self>| this.touch(this.is_held);
                        scrolled.update(cx, touch).ok();
                    }
                });
            },
        )
        .absolute()
        .size_0()
    }

    fn touch(&mut self, is_held: bool) {
        self.is_held = is_held;
        self.touched = Some(Instant::now());
    }
}

/// The message to an agent may be half written while the timeline moves.
fn writes_message(window: &Window) -> bool {
    let contexts = window.context_stack();
    contexts
        .iter()
        .any(|it| it.contains(crate::shell::COMPOSER))
}

/// The span of the item. Else what starts at the frame, to where the last of it ends. Else the
/// moment alone.
fn stretch(board: &Board, frame: Option<f64>, item: Option<&str>) -> Option<(f64, f64)> {
    if let Some(clip) = item.and_then(|id| board.clip(id)) {
        let from = frame.unwrap_or(clip.start);
        return Some((from, clip.end().max(from)));
    }
    let frame = frame?;
    let starting = board.clips().filter(|(_, clip)| clip.start == frame);
    let end = starting.map(|(_, clip)| clip.end()).fold(frame, f64::max);
    Some((frame, end))
}

fn told(reach: Reach, fps: f64) -> String {
    let at = |frame: f64| clock(frame / fps);
    match reach {
        Reach::Film => "Agent changed the whole film".to_string(),
        Reach::Places(count, _) => format!("Agent changed {count} places"),
        Reach::Stretch(from, to) if at(from) == at(to) => format!("Agent changed {}", at(from)),
        Reach::Stretch(from, to) => format!("Agent changed {} to {}", at(from), at(to)),
    }
}

impl Render for AgentChange {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_full = self.models.desk.read(cx).is_full();
        let shown = self.shown.take();
        let pill = shown.as_ref().filter(|_| !is_full);
        let pill = pill.map(|change| self.pill(change, cx));
        self.shown = shown;
        div()
            .absolute()
            .top(px(12.0))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(Self::ear(cx))
            .children(pill)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::board::tests::sample;

    #[test]
    fn a_stretch_is_the_item_or_all_that_starts_there_or_the_moment() {
        let board = sample();
        let words = |frame, item| {
            let (from, to) = stretch(&board, frame, item)?;
            Some(told(Reach::Stretch(from, to), 30.0))
        };
        let said = |text: &str| Some(text.to_string());
        assert_eq!(words(None, Some("b")), said("Agent changed 0:04 to 0:06"));
        assert_eq!(words(Some(120.0), None), said("Agent changed 0:04 to 0:06"));
        assert_eq!(words(Some(65.0), None), said("Agent changed 0:02"));
        assert_eq!(words(None, Some("gone")), None);
    }
}
