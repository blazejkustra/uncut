//! What Uncut needs on this Mac, in three short steps. It shows once by itself, and from the Help
//! menu whenever it is wanted.

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};

use super::transcript::SpeechModels;
use crate::analyses::{Analyses, is_ready};
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, Notice, Popups, Scrollbar, bottom_fade, icon, sheet_with, words};
use crate::settings::rows_of;
use crate::setup::{Machine, ProgramKind, ProgramState, SetupOrder, SetupState, machine, order};
use crate::theme;

const WIDTH: f32 = 560.0;
/// Of every step, so that the buttons stay where they are.
const HEIGHT: f32 = 312.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Agent,
    Tools,
    Ready,
}

impl Step {
    const ALL: [Self; 3] = [Self::Agent, Self::Tools, Self::Ready];

    fn title(self) -> &'static str {
        match self {
            Self::Agent => "Set up Uncut",
            Self::Tools => "Video and speech",
            Self::Ready => "Ready to start",
        }
    }

    fn at(self, distance: isize) -> Option<Self> {
        Self::ALL
            .get((self as usize).checked_add_signed(distance)?)
            .copied()
    }
}

struct FirstStart {
    step: Step,
    analyses: Entity<Analyses>,
    speech: Entity<SpeechModels>,
    scroll: ScrollHandle,
}

pub fn open(models: &Models, window: &mut Window, cx: &mut App) {
    let analyses = models.analyses.clone();
    let view = cx.new(|cx| {
        cx.observe(&machine(cx), |_, _, cx| cx.notify()).detach();
        cx.observe(&analyses, |_, _, cx| cx.notify()).detach();
        cx.on_release(|_, cx| order(SetupOrder::FinishFirstStart, cx))
            .detach();
        FirstStart {
            step: Step::Agent,
            speech: cx.new(|cx| SpeechModels::only_the_used(&analyses, cx)),
            analyses,
            scroll: ScrollHandle::new(),
        }
    });
    Popups::open_sheet(view.into(), window, cx);
}

/// Shows it over the welcome screen when this is the first start.
pub fn offer(models: &Models, window: &mut Window, cx: &mut App) {
    let is_free = models.session.read(cx).open().is_none() && !models.popups.read(cx).is_open();
    if is_free && machine(cx).update(cx, |machine, _| Machine::take_first_start(machine)) {
        open(models, window, cx);
    }
}

fn lead(text: &'static str) -> AnyElement {
    words(text, theme::BODY, theme::TEXT_2)
        .id(text)
        .role(Role::Note)
        .aria_label(text)
        .whitespace_normal()
        .pb(px(10.0))
        .into_any_element()
}

fn drawn(rows: Vec<crate::settings::Row>) -> impl Iterator<Item = AnyElement> {
    rows.into_iter().map(crate::settings::Row::draw)
}

/// The programs that Uncut works badly without.
fn missing(state: &SetupState) -> Vec<&'static str> {
    let is_ready = |it: &&crate::setup::Program| matches!(it.state, ProgramState::Ready(_));
    let of = |kind| state.programs.iter().filter(move |it| it.kind == kind);
    let agent = of(ProgramKind::Agent).find(is_ready).is_none();
    let agent = agent.then_some("an agent");
    let tools = of(ProgramKind::Tool).filter(|it| !is_ready(it));
    agent.into_iter().chain(tools.map(|it| it.name)).collect()
}

fn point(mark: Icon, ink: gpui::Rgba, text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    div()
        .id(text.clone())
        .role(Role::Note)
        .aria_label(text.clone())
        .flex()
        .gap(px(12.0))
        .py(px(8.0))
        .child(div().pt(px(1.0)).child(icon(mark, 16.0, ink)))
        .child(
            words(text, theme::BODY, theme::TEXT)
                .whitespace_normal()
                .flex_1()
                .min_w_0(),
        )
        .into_any_element()
}

impl FirstStart {
    fn go(&mut self, distance: isize, cx: &mut Context<Self>) {
        if let Some(step) = self.step.at(distance) {
            self.step = step;
            self.scroll = ScrollHandle::new();
            cx.notify();
        }
    }

    fn agent(state: &SetupState) -> Vec<AnyElement> {
        let about = "An agent edits with you. One of these is enough, and it keeps the sign-in it \
                     already has: a plan, a key or a cloud provider.";
        let rows = drawn(rows_of(state, &[ProgramKind::Agent]));
        std::iter::once(lead(about)).chain(rows).collect()
    }

    fn tools(&self, state: &SetupState) -> Vec<AnyElement> {
        let about = "FFmpeg is needed. The others can wait until you want them.";
        let mut shown = vec![lead(about)];
        for kind in [ProgramKind::Tool, ProgramKind::Extra] {
            for (program, row) in state
                .programs
                .iter()
                .filter(|it| it.kind == kind)
                .zip(rows_of(state, &[kind]))
            {
                shown.push(row.draw());
                if program.id == "whisper" {
                    shown.push(
                        div()
                            .pl(px(16.0))
                            .child(self.speech.clone())
                            .into_any_element(),
                    );
                }
            }
        }
        shown
    }

    fn ready(&self, state: &SetupState, cx: &App) -> Vec<AnyElement> {
        let mut shown = vec![
            point(
                Icon::Media,
                theme::TEXT_2,
                "Drop footage on the window and describe the video you want.",
            ),
            point(
                Icon::Undo,
                theme::TEXT_2,
                "Every change is in the history, the agent's too, and you can take it back.",
            ),
        ];
        let missing = missing(state);
        if !missing.is_empty() {
            let text = format!(
                "Still missing: {}. You can look around without it, and set it up later.",
                missing.join(" and ")
            );
            shown.push(point(Icon::Warning, theme::WARNING, text));
        }
        let speech = self.analyses.read(cx).speech_models();
        if speech.is_some_and(|speech| !is_ready(speech)) {
            let text =
                "Transcripts need the speech model. Uncut offers it when you first ask for one.";
            shown.push(point(Icon::Transcript, theme::TEXT_2, text));
        }
        if state.usage.is_sent {
            let text = "Uncut sends anonymous usage counts, never your footage or prompts. You can \
                        turn it off in Settings.";
            shown.push(point(Icon::Info, theme::TEXT_2, text));
        }
        shown.push(point(
            Icon::Info,
            theme::TEXT_2,
            "This guide is in the Help menu, under Set Up Uncut.",
        ));
        shown
    }

    fn buttons(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let close = |id: &'static str, label: &'static str| {
            let button = match id {
                "start" => Button::primary(id, label),
                _ => Button::quiet(id, label).colour(theme::TEXT_2),
            };
            button.on_press(|_, window, cx| window.defer(cx, Popups::close_sheet))
        };
        let back = Button::secondary("back", "Back")
            .on_press(cx.listener(|this, _, _, cx| this.go(-1, cx)));
        let next =
            Button::primary("next", "Next").on_press(cx.listener(|this, _, _, cx| this.go(1, cx)));
        let again = || {
            Button::quiet("look-again", "Check again")
                .colour(theme::TEXT_2)
                .on_press(|_, _, cx| order(SetupOrder::CheckPrograms, cx))
        };
        match self.step {
            Step::Agent => vec![
                close("skip", "Skip setup").into_any_element(),
                again().into_any_element(),
                next.into_any_element(),
            ],
            Step::Tools => vec![
                again().into_any_element(),
                back.into_any_element(),
                next.into_any_element(),
            ],
            Step::Ready => vec![
                back.into_any_element(),
                close("start", "Start").into_any_element(),
            ],
        }
    }
}

impl Render for FirstStart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = machine(cx).read(cx).state().clone();
        let shown = match self.step {
            Step::Agent => Self::agent(&state),
            Step::Tools => self.tools(&state),
            Step::Ready => self.ready(&state, cx),
        };
        let problem = state.problem.as_ref().map(|problem| {
            let notice = Notice::new("setup-problem", problem.text.clone());
            div().pb(px(12.0)).child(notice)
        });
        let body = div()
            .id("first-start")
            .h(px(HEIGHT))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .children(problem)
            .children(shown);
        let body = div()
            .relative()
            .child(body)
            .child(bottom_fade(&self.scroll, theme::SHEET))
            .child(Scrollbar::new("first-start-scrollbar", &self.scroll));
        let place = format!("{} of {}", self.step as usize + 1, Step::ALL.len());
        let title = match self.step {
            Step::Ready if !missing(&state).is_empty() => "Almost ready",
            step => step.title(),
        };
        sheet_with(title, WIDTH, Some(place.into()), body, self.buttons(cx))
    }
}
