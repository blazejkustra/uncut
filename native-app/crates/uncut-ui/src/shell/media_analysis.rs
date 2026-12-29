//! What can be found out about a media of the library, and how far that is.

use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use uncut_model::Media;
use uncut_protocol::AnalyzerName;

use super::transcript::progress;
use crate::analyses::{analyzers_for, in_words};
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, Entry, Item, icon, words};
use crate::theme;

fn does(analyzer: AnalyzerName) -> &'static str {
    match analyzer {
        AnalyzerName::Loudness => "Find silences and loudness",
        AnalyzerName::Beats => "Find the beats",
        AnalyzerName::Transcript => "Transcribe",
        AnalyzerName::Video => "Find moves and still parts",
    }
}

fn failed(analyzer: AnalyzerName) -> &'static str {
    match analyzer {
        AnalyzerName::Loudness => "No levels",
        AnalyzerName::Beats => "No beats",
        AnalyzerName::Transcript => "No words",
        AnalyzerName::Video => "No moves",
    }
}

/// The analyses that a media can have, for its menu.
pub fn entries(models: &Models, media: &Media, cx: &App) -> Vec<Entry> {
    let analyses = models.analyses.read(cx);
    let runs = |analyzer| {
        let mut active = analyses.active(&media.id, cx);
        active.any(|job| job.analyzer == analyzer)
    };
    let entry = |analyzer: AnalyzerName| {
        let (model, id) = (models.analyses.clone(), media.id.clone());
        Item::new(does(analyzer), move |_, cx| {
            model.update(cx, |it, cx| it.start(&id, &[analyzer], cx));
        })
        .disabled(runs(analyzer).then_some("It is at it already"))
        .into()
    };
    analyzers_for(media).into_iter().map(entry).collect()
}

/// Lies over the lower edge of a tile while something is found out about it, or when that failed.
pub fn over(models: &Models, media: &Media, cx: &App) -> Option<AnyElement> {
    let analyses = models.analyses.read(cx);
    let ground = || {
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .bg(theme::faded(0x000000, 0.85))
    };
    if let Some(job) = analyses.active(&media.id, cx).next() {
        let text = SharedString::from(in_words(job));
        let (model, id) = (models.analyses.clone(), job.id.clone());
        let stop = Button::icon(
            SharedString::from(format!("stop-{id}")),
            Icon::Close,
            format!("Stop: {text}"),
        )
        .height(20.0)
        .icon_size(11.0)
        .on_press(move |_, _, cx| model.update(cx, |it, cx| it.cancel(&id, cx)));
        let line = div()
            .flex()
            .items_center()
            .pl(px(6.0))
            .child(
                words(text.clone(), theme::TINY, theme::TEXT)
                    .truncate()
                    .flex_1()
                    .min_w_0(),
            )
            .child(stop);
        return Some(
            ground()
                .id("analysing")
                .role(Role::Status)
                .aria_label(text)
                .child(line)
                .child(progress(job.progress as f32))
                .into_any_element(),
        );
    }
    let failure = analyzers_for(media).into_iter().find_map(|analyzer| {
        let why = analyses.failure(&media.id, analyzer, cx)?;
        Some((analyzer, why))
    });
    let (analyzer, why) = failure?;
    let (model, id) = (models.analyses.clone(), media.id.clone());
    let again = Button::quiet(SharedString::from(format!("again-{id}")), "Try again")
        .named(format!("{}. {why} Try again.", failed(analyzer)))
        .size(theme::TINY)
        .height(20.0)
        .padding(4.0)
        .on_press(move |_, _, cx| {
            model.update(cx, |it, cx| it.start(&id, &[analyzer], cx));
        });
    let text = failed(analyzer);
    Some(
        ground()
            .id("not-analysed")
            .role(Role::Alert)
            .aria_label(format!("{text}. {why}"))
            .flex()
            .items_center()
            .pl(px(6.0))
            .gap(px(4.0))
            .child(icon(Icon::Warning, 12.0, theme::WARNING))
            .child(
                words(text, theme::TINY, theme::TEXT_2)
                    .truncate()
                    .flex_1()
                    .min_w_0(),
            )
            .child(again)
            .into_any_element(),
    )
}
