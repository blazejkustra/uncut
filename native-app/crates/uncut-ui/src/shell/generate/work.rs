//! What is being made, and what became of the last one.

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use jiff::Timestamp;
use uncut_protocol::{GenerateJob, GeneratePhase};

use super::Generate;
use crate::assets::Icon;
use crate::desk::Section;
use crate::making::{again, runs};
use crate::parts::{Button, Look as _, icon, words};
use crate::shell::library::add_to_timeline;
use crate::theme;

impl Generate {
    pub(super) fn work(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let jobs: Vec<GenerateJob> = {
            let making = self.making.read(cx);
            making.jobs(cx).into_iter().cloned().collect()
        };
        let is_read = self.making.read(cx).is_read();
        let refused = self.making.read(cx).refused().cloned();
        let has_form = self.generator(cx).is_some();
        let refused = refused.filter(|_| is_read && has_form);
        let working = jobs.iter().filter(|job| runs(job));
        let mut rows: Vec<AnyElement> = working.map(|job| self.running(job)).collect();
        rows.extend(refused.map(|why| problem("refused", why, None)));
        let is_over =
            |job: &&GenerateJob| matches!(job.phase, GeneratePhase::Done | GeneratePhase::Failed);
        if rows.is_empty()
            && let Some(last) = jobs.iter().rev().find(is_over)
        {
            rows.push(match last.phase {
                GeneratePhase::Failed => self.failed(last, cx),
                _ => self.done(last, cx),
            });
        }
        rows
    }

    fn running(&self, job: &GenerateJob) -> AnyElement {
        let status = job.status.clone().unwrap_or_else(|| "Working".to_string());
        let status = status.trim_end_matches('…').to_string();
        let seconds = seconds_since(&job.started_at);
        let (making, own) = (self.making.clone(), job.clone());
        let cancel = small(Button::secondary(
            SharedString::from(format!("cancel {}", job.id)),
            "Cancel",
        ))
        .on_press(move |_, _, cx| {
            making.update(cx, |making, cx| making.cancel(&own, cx));
        });
        div()
            .id(SharedString::from(job.id.clone()))
            .role(Role::Status)
            .aria_label(format!("{status}: {}", job.prompt))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(words(status, theme::BODY, theme::TEXT_2).truncate())
                    .child(words(job.prompt.clone(), theme::SMALL, theme::TEXT_3).truncate()),
            )
            .children(seconds.map(|seconds| {
                words(format!("{seconds} s"), theme::SMALL, theme::TEXT_3).figures()
            }))
            .child(cancel)
            .into_any_element()
    }

    fn failed(&self, job: &GenerateJob, cx: &mut Context<Self>) -> AnyElement {
        let why = job.error.clone();
        let why = why.unwrap_or_else(|| "It couldn't be made.".to_string());
        let (making, request) = (self.making.clone(), again(job));
        let retry = small(Button::secondary("try-again", "Try again")).on_press(cx.listener(
            move |_, _, _, cx| {
                let request = request.clone();
                making.update(cx, |making, cx| making.start(request, cx));
            },
        ));
        problem("failed", why, Some(retry))
    }

    fn done(&self, job: &GenerateJob, cx: &mut Context<Self>) -> AnyElement {
        let name = job.name.clone().unwrap_or_default();
        let is_placed = job.placed == Some(true);
        let text = match is_placed {
            true => format!("{name} is on the timeline and in Media."),
            false => format!("{name} is in Media."),
        };
        let desk = self.models.desk.clone();
        let show =
            small(Button::quiet("show-in-media", "Show in Media")).on_press(move |_, _, cx| {
                desk.update(cx, |desk, cx| desk.open_section(Section::Media, cx));
            });
        let made = job.media_id.clone().and_then(|id| {
            let board = self.models.session.read(cx).kept_board()?;
            let media = board.project.media.iter().find(|it| it.id == id);
            media.cloned()
        });
        let models = self.models.clone();
        let add = made.filter(|_| !is_placed).map(|media| {
            small(Button::quiet("add-made", "Add to timeline"))
                .on_press(move |_, window, cx| add_to_timeline(&models, &media, window, cx))
        });
        div()
            .id("done")
            .role(Role::Status)
            .aria_label(text.clone())
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.0))
            .child(words(text, theme::BODY, theme::TEXT_2).whitespace_normal())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .ml(px(-8.0))
                    .gap(px(2.0))
                    .child(show)
                    .children(add),
            )
            .into_any_element()
    }
}

pub(super) fn small(button: Button) -> Button {
    button.size(theme::SMALL).height(theme::DENSE)
}

pub(super) fn problem(id: &'static str, why: String, help: Option<Button>) -> AnyElement {
    div()
        .id(id)
        .role(Role::Alert)
        .aria_label(why.clone())
        .flex()
        .gap(px(8.0))
        .child(
            div()
                .pt(px(2.0))
                .child(icon(Icon::Warning, 14.0, theme::WARNING)),
        )
        .child(
            words(why, theme::BODY, theme::TEXT_2)
                .whitespace_normal()
                .flex_1()
                .min_w_0(),
        )
        .children(help)
        .into_any_element()
}

fn seconds_since(then: &str) -> Option<i64> {
    let then: Timestamp = then.parse().ok()?;
    Some((Timestamp::now().as_second() - then.as_second()).max(0))
}
