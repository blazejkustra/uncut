//! The speech models: their size, their download, and the one that is used.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_protocol::{DownloadPhase, ModelDownload, TranscriptionState, WhisperModel};

use super::notes::progress;
use crate::analyses::{Analyses, amount, download_of};
use crate::assets::Icon;
use crate::parts::{Button, Look as _, Notice, icon, words};
use crate::theme;

const WIDTH: f32 = 340.0;

pub struct SpeechModels {
    analyses: Entity<Analyses>,
    is_panel: bool,
    shows_all: bool,
}

/// What stands under the name of a model.
fn state_of(model: &WhisperModel, download: Option<&ModelDownload>) -> (SharedString, bool) {
    let size = amount(model.bytes);
    let Some(download) = download.filter(|_| !model.installed) else {
        let languages = match model.multilingual {
            true => "all languages",
            false => "English only",
        };
        return (format!("{size}, {languages}").into(), false);
    };
    let here = amount(download.received);
    let whole = amount(download.total.unwrap_or(model.bytes));
    match download.phase {
        DownloadPhase::Failed => {
            let why = download.error.clone();
            (
                why.unwrap_or_else(|| "The download failed.".to_string())
                    .into(),
                true,
            )
        }
        DownloadPhase::Cancelled => (format!("Stopped at {here} of {whole}").into(), false),
        DownloadPhase::Downloading | DownloadPhase::Done => {
            (format!("{here} of {whole}").into(), false)
        }
    }
}

fn part_of(model: &WhisperModel, download: &ModelDownload) -> f32 {
    let whole = download.total.unwrap_or(model.bytes).max(1);
    download.received as f32 / whole as f32
}

impl SpeechModels {
    /// For a page of its own ground.
    pub fn new(analyses: &Entity<Analyses>, cx: &mut Context<Self>) -> Self {
        cx.observe(analyses, |_, _, cx| cx.notify()).detach();
        Self {
            analyses: analyses.clone(),
            is_panel: false,
            shows_all: true,
        }
    }

    /// Only the one that transcripts use, in a list of other things.
    pub fn only_the_used(analyses: &Entity<Analyses>, cx: &mut Context<Self>) -> Self {
        Self {
            shows_all: false,
            ..Self::new(analyses, cx)
        }
    }

    pub fn in_a_panel(analyses: &Entity<Analyses>, cx: &mut Context<Self>) -> Self {
        Self {
            is_panel: true,
            ..Self::new(analyses, cx)
        }
    }

    fn action(
        &self,
        model: &WhisperModel,
        download: Option<&ModelDownload>,
        is_used: bool,
    ) -> AnyElement {
        let id = |what: &str| SharedString::from(format!("{what}-{}", model.id));
        let (analyses, wanted) = (self.analyses.clone(), model.id.clone());
        let button = |what: &str, label: &'static str| {
            Button::secondary(id(what), label)
                .named(format!("{label} {}", model.name))
                .height(theme::DENSE)
                .size(theme::SMALL)
        };
        let phase = download.map(|it| it.phase);
        match (model.installed, phase) {
            (true, _) if is_used => div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .child(icon(Icon::Check, 14.0, theme::ACCENT))
                .child(words("In use", theme::SMALL, theme::TEXT_2))
                .into_any_element(),
            (true, _) => button("use", "Use")
                .on_press(move |_, _, cx| {
                    analyses.update(cx, |it, cx| it.use_model(&wanted, cx));
                })
                .into_any_element(),
            (false, Some(DownloadPhase::Downloading)) => button("stop", "Stop")
                .on_press(move |_, _, cx| {
                    analyses.update(cx, |it, cx| it.stop_download(&wanted, cx));
                })
                .into_any_element(),
            (false, phase) => {
                let has_part = download.is_some_and(|it| it.received > 0);
                let label = match phase {
                    Some(DownloadPhase::Cancelled) => "Resume",
                    Some(_) if has_part => "Resume",
                    Some(DownloadPhase::Failed) => "Try again",
                    _ => "Download",
                };
                button("download", label)
                    .on_press(move |_, _, cx| {
                        analyses.update(cx, |it, cx| it.download(&wanted, cx));
                    })
                    .into_any_element()
            }
        }
    }

    fn row(&self, state: &TranscriptionState, model: &WhisperModel) -> AnyElement {
        let download = download_of(state, &model.id);
        let is_used = state.selected == model.id;
        let (says, is_wrong) = state_of(model, download);
        let runs = download.filter(|it| it.phase == DownloadPhase::Downloading);
        let names = div()
            .flex_1()
            .min_w_0()
            .child(words(model.name.clone(), theme::BODY, theme::TEXT).truncate())
            .child(match is_wrong {
                true => Notice::new("wrong", says.clone()).into_any_element(),
                false => words(says.clone(), theme::SMALL, theme::TEXT_3)
                    .figures()
                    .whitespace_normal()
                    .into_any_element(),
            });
        div()
            .id(SharedString::from(model.id.clone()))
            .role(Role::ListItem)
            .aria_label(format!("{}, {says}", model.name))
            .aria_selected(is_used)
            .py(px(8.0))
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(names)
                    .child(self.action(model, download, is_used)),
            )
            .children(runs.map(|download| progress(part_of(model, download))))
            .into_any_element()
    }
}

impl Render for SpeechModels {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let analyses = self.analyses.read(cx);
        let state = analyses.speech_models();
        let shown = state.map(|state| {
            let is_shown =
                |it: &&WhisperModel| it.id == state.selected || (it.offered && self.shows_all);
            let models = state.models.iter().filter(is_shown);
            models.map(|it| self.row(state, it)).collect::<Vec<_>>()
        });
        let loading = shown
            .is_none()
            .then(|| words("Loading…", theme::SMALL, theme::TEXT_3).py(px(8.0)));
        let problem = analyses
            .problem
            .clone()
            .filter(|_| self.is_panel || !self.shows_all);
        let head = self
            .is_panel
            .then(|| words("Speech model", theme::BODY, theme::TEXT).font_weight(theme::SEMIBOLD));
        let about =
            "Uncut writes down speech on this Mac. A larger model hears more, and takes longer.";
        let about = self.shows_all.then(|| {
            words(about, theme::SMALL, theme::TEXT_3)
                .whitespace_normal()
                .py(px(4.0))
        });
        div()
            .id("speech-models")
            .role(Role::List)
            .aria_label("Speech models")
            .flex()
            .flex_col()
            .when(self.is_panel, |it| {
                it.popover()
                    .rounded(theme::RADIUS_BLOCK)
                    .w(px(WIDTH))
                    .p(px(16.0))
            })
            .children(head)
            .children(about)
            .children(shown.into_iter().flatten())
            .children(loading)
            .children(problem.map(|why| Notice::new("model-problem", why)))
    }
}
