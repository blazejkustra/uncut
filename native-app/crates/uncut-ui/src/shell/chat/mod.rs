//! The chat's column: which agent, what was said and done, what waits for an answer, and the
//! composer.

mod brief;
mod change;
mod cold;
mod composer;
mod critic;
mod dock;
mod head;
mod kit_change;
mod log;
mod models;
mod plan;
mod plan_edit;
mod suggest;
mod thread;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, AppContext as _, Context, Entity, FollowMode, InteractiveElement as _, IntoElement,
    ListAlignment, ListState, ParentElement as _, Render, Role, StatefulInteractiveElement as _,
    Styled as _, Task, Window, div, list, px,
};
use gpui_kit::component::input::InputState;
use gpui_kit::component::text::TextViewState;

use self::composer::Answered;
pub use self::composer::{
    COMPOSER, Composer, chips_row, composer, file_chip, place_of, send_button,
};
pub use self::models::model_button;
pub use self::plan::PlanPage;
pub use self::suggest::{item_chip, moment_chip, words_chip};
use crate::agent::{Agent, Piece, Reply, Request, RequestKind, Turn, linked, whole_words};
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, Look as _, Scrollbar, nothing};
use crate::setup::machine;
use crate::shell::start::centred;
use crate::theme;

const SIDE: f32 = 16.0;
/// From here on a step says how long it takes.
const LONG_STEP: Duration = Duration::from_secs(20);
const SECOND: Duration = Duration::from_secs(1);

pub struct Chat {
    models: Models,
    pub composer: Entity<Composer>,
    turns: Vec<Arc<Turn>>,
    list: ListState,
    /// The agent's texts by turn and piece, of the turns that were on screen. They keep their
    /// selection while they grow.
    texts: HashMap<(String, usize), Written>,
    answer: dock::Draft,
    clock: Option<Task<()>>,
    /// The storyboard request that opened the plan.
    plan_asked: Option<String>,
    /// The answer after which the user doesn't want to hear of a forgotten chat.
    is_told: Option<String>,
}

struct Written {
    state: Entity<TextViewState>,
    /// What it was made from.
    source: String,
    /// How long the film was, since times inside it are links.
    end: f64,
}

impl Chat {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_in(&models.talk, window, |this, _, window, cx| {
            this.take(window, cx);
        })
        .detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.kits, |_, _, cx| cx.notify()).detach();
        cx.observe(&machine(cx), |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |this, _, cx| {
            if !this.turns.is_empty() {
                cx.notify();
            }
        })
        .detach();
        let list = ListState::new(0, ListAlignment::Top, px(400.0));
        list.set_follow_mode(FollowMode::Tail);
        let chat = cx.weak_entity();
        list.set_scroll_handler(move |_, _, cx| {
            chat.update(cx, |_, cx| cx.notify()).ok();
        });
        let words = cx.new(|cx| InputState::new(window, cx).placeholder("Something else"));
        cx.observe(&words, |_, _, cx| cx.notify()).detach();
        let composer = cx.new(|cx| Composer::new(models.clone(), window, cx));
        cx.subscribe(&composer, |this, _, answered: &Answered, cx| {
            this.reply(answered.is_yes, cx);
        })
        .detach();
        Self {
            composer,
            models,
            turns: Vec::new(),
            list,
            texts: HashMap::new(),
            answer: dock::Draft::new(words),
            clock: None,
            plan_asked: None,
            is_told: None,
        }
    }

    fn agent<'a>(&self, cx: &'a Context<Self>) -> Option<&'a Agent> {
        self.models.talk.read(cx).agent()
    }

    fn take(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let turns = self.models.talk.read(cx).turns();
        let is_same_chat = turns
            .iter()
            .zip(&self.turns)
            .all(|(new, old)| new.id == old.id);
        if !is_same_chat || turns.len() < self.turns.len() || self.turns.is_empty() {
            self.texts.clear();
            self.list.reset(turns.len());
            self.list.set_follow_mode(FollowMode::Tail);
        } else {
            self.follow(&turns);
        }
        let changed = self.changed(&turns);
        self.turns = turns;
        self.write_again(&changed, cx);
        let top = self.request(cx);
        self.answer.switch(top.as_deref(), window, cx);
        self.tick(window, cx);
        self.open_plan(cx);
        cx.notify();
    }

    /// A storyboard that waits for a yes opens by itself, once.
    fn open_plan(&mut self, cx: &mut Context<Self>) {
        let asks = self
            .request(cx)
            .filter(|it| matches!(it.kind, RequestKind::Storyboard))
            .map(|it| it.id.clone());
        if asks != self.plan_asked {
            let shows = asks.is_some();
            self.plan_asked = asks;
            let desk = self.models.desk.clone();
            desk.update(cx, |desk, cx| desk.show_plan(shows, cx));
        }
    }

    fn follow(&self, turns: &[Arc<Turn>]) {
        let old = self.turns.len();
        for (index, (new, old)) in turns.iter().zip(&self.turns).enumerate() {
            if !Arc::ptr_eq(new, old) {
                self.list.remeasure_items(index..index + 1);
            }
        }
        if turns.len() > old {
            self.list.splice(old..old, turns.len() - old);
            self.list.scroll_to_end();
        }
    }

    fn changed(&self, turns: &[Arc<Turn>]) -> Vec<Arc<Turn>> {
        let pairs = turns.iter().zip(&self.turns);
        let changed = pairs.filter(|(new, old)| !Arc::ptr_eq(new, old));
        changed.map(|(new, _)| new.clone()).collect()
    }

    /// Texts that were on screen take their new words before they are drawn again.
    fn write_again(&mut self, turns: &[Arc<Turn>], cx: &mut Context<Self>) {
        for turn in turns {
            for at in 0..turn.pieces.len() {
                if self.texts.contains_key(&(turn.id.clone(), at)) {
                    self.text(turn, at, cx);
                }
            }
        }
    }

    /// The text of a piece as Markdown, made when it is first drawn.
    fn text(
        &mut self,
        turn: &Turn,
        at: usize,
        cx: &mut Context<Self>,
    ) -> Option<Entity<TextViewState>> {
        let Piece::Text { text, live } = turn.pieces.get(at)? else {
            return None;
        };
        let transport = self.models.transport.read(cx);
        let end = (transport.end() / transport.fps()).max(1.0);
        let source = if *live { whole_words(text) } else { text };
        let written = self
            .texts
            .entry((turn.id.clone(), at))
            .or_insert_with(|| Written {
                state: cx.new(|cx| TextViewState::markdown("", cx)),
                source: String::new(),
                end: 0.0,
            });
        if written.source != source || written.end != end {
            source.clone_into(&mut written.source);
            written.end = end;
            let shown = self.models.session.read(cx).in_prose(source);
            let shown = linked(&shown, end);
            let state = &written.state;
            state.update(cx, |state, cx| state.set_text(&shown, cx));
        }
        Some(written.state.clone())
    }

    /// Draws again once a second, only while a time that shows is running.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let agent = self.agent(cx);
        let ends = agent.and_then(|agent| agent.requests.first()?.until);
        let since = agent.and_then(|agent| Some(agent.now.as_ref()?.since));
        let cools = agent.and_then(|agent| Some(agent.cooling.as_ref()?.forgotten_at));
        let wait = match (ends, since, cools) {
            (Some(until), _, _) if until > now => Some(SECOND),
            (_, Some(since), _) => Some(LONG_STEP.saturating_sub(now - since).max(SECOND)),
            (_, _, Some(until)) if until > now => Some(until - now),
            _ => None,
        };
        self.clock = wait.map(|wait| {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(wait).await;
                this.update_in(cx, |this, window, cx| {
                    this.tick(window, cx);
                    cx.notify();
                })
                .ok();
            })
        });
    }

    /// Answers the request on top. Says whether there was one that takes this answer.
    pub fn reply(&mut self, is_yes: bool, cx: &mut Context<Self>) -> bool {
        let Some(request) = self.request(cx) else {
            return false;
        };
        let reply = match (&request.kind, is_yes) {
            (RequestKind::Storyboard, _) => Some(self.storyboard_reply(&request, is_yes, cx)),
            (_, true) => self.answer.reply(&request, cx),
            (_, false) => Some(Reply::No),
        };
        if let Some(reply) = reply {
            self.send_reply(&request, reply, cx);
        }
        true
    }

    /// Chooses an answer of the question on top by its number.
    pub fn choose(&mut self, number: usize, cx: &mut Context<Self>) -> bool {
        let Some(request) = self.request(cx) else {
            return false;
        };
        self.answer.choose(&request, number, cx)
    }

    fn request(&self, cx: &Context<Self>) -> Option<Arc<Request>> {
        self.agent(cx)?.requests.first().cloned()
    }

    /// Whether new words stay in sight.
    #[cfg(feature = "driver")]
    pub fn follows(&self) -> bool {
        self.list.is_following_tail()
    }

    /// Down to the turn that runs, and along with it.
    pub fn to_latest(&self) {
        self.list.set_follow_mode(FollowMode::Tail);
        self.list.scroll_to_end();
    }

    fn latest(&self) -> Option<AnyElement> {
        if self.turns.is_empty() || self.list.is_following_tail() {
            return None;
        }
        let list = self.list.clone();
        let button = Button::secondary("latest", "Latest")
            .with_icon(Icon::ArrowDown)
            .size(theme::SMALL)
            .on_press(move |_, window, _| {
                list.set_follow_mode(FollowMode::Tail);
                list.scroll_to_end();
                window.refresh();
            });
        let place = div()
            .absolute()
            .bottom(px(8.0))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(div().rounded(theme::RADIUS_CONTROL).popover().child(button));
        Some(place.into_any_element())
    }

    fn empty(&self, cx: &Context<Self>) -> AnyElement {
        let is_queued = self.agent(cx).is_some_and(|agent| agent.queued.is_some());
        if is_queued || self.models.talk.read(cx).first().is_some() {
            return div().flex_1().into_any_element();
        }
        let session = self.models.session.read(cx);
        let has_media = session
            .open()
            .is_some_and(|open| !open.snapshot.project.media.is_empty());
        let (first, second) = match has_media {
            true => (
                "Say what should change",
                "Type @ to point at a clip, a track or a time.",
            ),
            false => (
                "Drop footage anywhere, or say what you want to make",
                "The agent works in the same timeline as you.",
            ),
        };
        div()
            .flex_1()
            .min_h_0()
            .child(nothing(first, second).px(px(40.0)))
            .into_any_element()
    }

    fn thread(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.turns.is_empty() {
            return self.empty(cx);
        }
        let rows = list(
            self.list.clone(),
            cx.processor(|this, index: usize, window, cx| this.turn(index, window, cx)),
        );
        div()
            .id("thread")
            .role(Role::Log)
            .aria_label("Messages")
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows.size_full())
            .child(Scrollbar::of_list("chat-scrollbar", &self.list))
            .children(self.latest())
            .into_any_element()
    }
}

impl Render for Chat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chat = div()
            .id("chat")
            .role(Role::Complementary)
            .aria_label("Chat")
            .size_full();
        if self.models.session.read(cx).begins() {
            let mut parts: Vec<_> = self.dock(window, cx).into_iter().collect();
            parts.push(self.composer.clone().into_any_element());
            return chat.child(centred(&self.models, parts));
        }
        chat.flex()
            .flex_col()
            .bg(theme::PANEL)
            .child(self.head(cx))
            .child(self.thread(cx))
            .children(self.dock(window, cx))
            .child(self.composer.clone())
    }
}
