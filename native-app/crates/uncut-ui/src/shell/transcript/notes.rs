//! What stands in the page for an item whose words aren't here.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px, relative,
};
use uncut_model::Id;
use uncut_protocol::{AnalysisJob, AnalyzerName};

use super::Transcript;
use super::rows::NOTE;
use crate::analyses::{Spoken, amount, in_words, is_ready, wanted_model};
use crate::assets::Icon;
use crate::parts::{Button, Look as _, Notice, words};
use crate::theme;
use crate::words::Block;

const WITH_BUTTON: f32 = 76.0;
const WITH_REASON: f32 = 116.0;
const WITH_LINE: f32 = 46.0;

/// The state of an item without words.
enum State {
    Quiet(&'static str),
    /// Its media stands above with the same state.
    Again,
    Unread(SharedString),
    Untranscribed,
    Working(Box<AnalysisJob>),
    Failed(SharedString),
}

fn small(text: impl Into<SharedString>, colour: gpui::Rgba) -> gpui::Stateful<gpui::Div> {
    let text = text.into();
    words(text.clone(), theme::SMALL, colour)
        .id(text.clone())
        .role(Role::Status)
        .aria_label(text)
        .whitespace_normal()
}

impl Transcript {
    fn state(&self, block: &Block, cx: &App) -> State {
        let analyses = self.models.analyses.read(cx);
        let mut active = analyses.active(&block.media, cx);
        let job = active.find(|job| job.analyzer == AnalyzerName::Transcript);
        match analyses.spoken(&block.media) {
            Some(Spoken::Here(_)) => State::Quiet("No speech in this part."),
            Some(Spoken::Silent) => State::Quiet("No sound to transcribe."),
            None | Some(Spoken::Reading) => State::Quiet("Loading…"),
            _ if block.is_repeat => State::Again,
            _ if job.is_some() => State::Working(Box::new(job.cloned().expect("a job runs"))),
            _ if analyses.is_transcribing(&block.media, cx) => {
                State::Quiet("Waiting to transcribe")
            }
            Some(Spoken::Failed(why)) => State::Unread(why.clone()),
            Some(Spoken::Missing) => {
                let failure = analyses.failure(&block.media, AnalyzerName::Transcript, cx);
                failure.map_or(State::Untranscribed, |why| State::Failed(why.into()))
            }
        }
    }

    pub(super) fn note_height(&self, block: &Block, cx: &App) -> f32 {
        match self.state(block, cx) {
            State::Quiet(_) | State::Again => NOTE,
            State::Working(_) => WITH_LINE,
            State::Unread(_) | State::Untranscribed => WITH_BUTTON,
            State::Failed(_) => WITH_REASON,
        }
    }

    fn transcribe(&self, block: &Block, label: &'static str) -> Button {
        let id = format!("transcribe-{}", block.media);
        self.transcribe_media(id, label.to_string(), vec![block.media.clone()])
            .named(format!("{label} {}", block.media_name))
    }

    fn transcribe_media(&self, id: String, label: String, media: Vec<Id>) -> Button {
        let analyses = self.models.analyses.clone();
        Button::secondary(SharedString::from(id), label)
            .height(theme::DENSE)
            .size(theme::SMALL)
            .on_press(move |_, _, cx| {
                analyses.update(cx, |it, cx| it.transcribe(media.clone(), cx));
            })
    }

    /// Beside the first of several that aren't transcribed.
    fn transcribe_all(&self, block: &Block, cx: &App) -> Option<Button> {
        let page = self.page(cx);
        let unread = page.blocks.iter();
        let unread = unread.filter(|block| matches!(self.state(block, cx), State::Untranscribed));
        let unread: Vec<Id> = unread.map(|block| block.media.clone()).collect();
        let is_first = unread.first() == Some(&block.media);
        (is_first && unread.len() > 1).then(|| {
            let label = format!("Transcribe all {}", unread.len());
            self.transcribe_media("transcribe-all".to_string(), label, unread)
        })
    }

    fn untranscribed(&self, cx: &App) -> SharedString {
        let analyses = self.models.analyses.read(cx);
        let state = analyses.speech_models();
        let missing = state
            .filter(|state| !is_ready(state))
            .and_then(wanted_model);
        match missing {
            Some(model) => format!(
                "Not transcribed yet. The first time downloads the speech model, {}.",
                amount(model.bytes)
            )
            .into(),
            None => "Not transcribed yet. This happens on your Mac.".into(),
        }
    }

    pub(super) fn note(&self, block: &Block, cx: &App) -> AnyElement {
        let stack = div().flex().flex_col().items_start().gap(px(8.0));
        match self.state(block, cx) {
            State::Quiet(text) => small(text, theme::TEXT_3).into_any_element(),
            State::Again => {
                small("Not transcribed yet, see above.", theme::TEXT_3).into_any_element()
            }
            State::Unread(why) => {
                let (analyses, media) = (self.models.analyses.clone(), block.media.clone());
                let again = Button::secondary("read-again", "Try again")
                    .height(theme::DENSE)
                    .size(theme::SMALL)
                    .on_press(move |_, _, cx| {
                        analyses.update(cx, |it, cx| it.read_words(&media, cx));
                    });
                Notice::new("unread", why).help(again).into_any_element()
            }
            State::Untranscribed => stack
                .child(small(self.untranscribed(cx), theme::TEXT_2))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(self.transcribe(block, "Transcribe"))
                        .children(self.transcribe_all(block, cx)),
                )
                .into_any_element(),
            State::Failed(why) => Notice::new("not-transcribed", why)
                .help(self.transcribe(block, "Try again"))
                .into_any_element(),
            State::Working(job) => self.working(&job, block),
        }
    }

    fn working(&self, job: &AnalysisJob, block: &Block) -> AnyElement {
        let (analyses, id) = (self.models.analyses.clone(), job.id.clone());
        let stop = Button::icon(
            SharedString::from(format!("stop-{id}")),
            Icon::Close,
            format!("Stop transcribing {}", block.media_name),
        )
        .height(theme::DENSE)
        .icon_size(12.0)
        .on_press(move |_, _, cx| analyses.update(cx, |it, cx| it.cancel(&id, cx)));
        let says = div()
            .flex()
            .items_center()
            .h(px(theme::DENSE))
            .child(small(in_words(job), theme::TEXT_2).figures().flex_1())
            .child(stop);
        div()
            .child(says)
            .child(progress(job.progress as f32))
            .into_any_element()
    }
}

/// 2 points high: how much is done.
pub fn progress(part: f32) -> impl IntoElement {
    let done = div()
        .h_full()
        .w(relative(part.clamp(0.0, 1.0)))
        .rounded(px(1.0))
        .bg(theme::ACCENT);
    div()
        .w_full()
        .h(px(2.0))
        .rounded(px(1.0))
        .bg(theme::faded(0xffffff, 0.1))
        .child(done)
}
