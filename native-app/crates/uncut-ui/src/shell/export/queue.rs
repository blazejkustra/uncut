//! The exports of this project that run, wait or have just ended.

use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, px,
};
use uncut_core::edit::FrameRange;
use uncut_core::ended::{EndedGraphic, ended_graphics, ended_sentence};
use uncut_protocol::{ExportJob, ExportPhase};

use super::ExportSheet;
use crate::assets::Icon;
use crate::away;
use crate::exports::{Exports, download, file_name, is_active, part_of, status};
use crate::left_out;
use crate::parts::{Button, Entry, Item, Look as _, Popups, notice_line, words};
use crate::theme;

pub const ROW: f32 = 40.0;
const MOST_ROWS: f32 = 3.0;
/// What the sheet takes of the window's height without this list.
const SHEET: f32 = 564.0;

/// 2 points high: what is done of an export.
fn progress_line(job: &ExportJob) -> impl IntoElement {
    let part = part_of(job).unwrap_or(0.0) as f32;
    let ink = match job.phase {
        ExportPhase::Failed => theme::ERROR,
        ExportPhase::Done => theme::OK,
        _ => theme::ACCENT,
    };
    div()
        .w_full()
        .h(px(2.0))
        .rounded(px(1.0))
        .bg(theme::BORDER)
        .child(
            div()
                .h_full()
                .w(gpui::relative(part))
                .rounded(px(1.0))
                .bg(ink),
        )
}

fn more_entries(job: &ExportJob, can_repeat: bool, exports: &Entity<Exports>) -> Vec<Entry> {
    let mut entries = Vec::new();
    if job.phase == ExportPhase::Done {
        let output = job.output.clone();
        let copy = Item::new("Copy path", move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(output.clone()));
        });
        entries.push(copy.into());
    }
    if let Some(warnings) = job
        .warnings
        .clone()
        .filter(|_| job.phase == ExportPhase::Done)
    {
        let name = file_name(&job.output).to_string();
        let about = Item::new("What isn't as in the project", move |window, cx| {
            left_out::list(format!("What to know about {name}"), &warnings, window, cx);
        });
        entries.push(about.into());
    }
    if can_repeat && job.phase != ExportPhase::Failed && !is_active(job) {
        let (exports, id) = (exports.clone(), job.id.clone());
        let again = Item::new("Export again", move |window, cx| {
            exports.update(cx, |exports, cx| exports.repeat(&id, window, cx));
        });
        entries.push(again.into());
    }
    entries
}

fn row(
    job: &ExportJob,
    can_repeat: bool,
    exports: &Entity<Exports>,
    show_ended: Option<Button>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let name: SharedString = file_name(&job.output).to_string().into();
    let state: SharedString = status(job).into();
    let has_failed = job.phase == ExportPhase::Failed;
    let id = |part: &str| SharedString::from(format!("{part}-{}", job.id));
    let show = (job.phase == ExportPhase::Done).then(|| {
        if let Some(away) = away::of(window, cx) {
            let (done, is_fetching) = (job.clone(), away.read(cx).is_fetching(&job.id));
            return Button::secondary(id("download"), "Download…")
                .size(theme::SMALL)
                .height(theme::DENSE)
                .disabled(is_fetching.then_some("It is on its way"))
                .on_press(move |_, window, cx| download(&done, window, cx));
        }
        let output = job.output.clone();
        Button::secondary(id("reveal"), "Show in Finder")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(move |_, _, cx| cx.reveal_path(output.as_ref()))
    });
    let repeat = (has_failed && can_repeat).then(|| {
        let (exports, id) = (exports.clone(), job.id.clone());
        Button::secondary("try-again", "Try again")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(move |_, window, cx| {
                exports.update(cx, |exports, cx| exports.repeat(&id, window, cx));
            })
    });
    let more = (!more_entries(job, can_repeat, exports).is_empty()).then(|| {
        let (job, exports) = (job.clone(), exports.clone());
        Button::icon(id("more"), Icon::More, format!("More for {name}"))
            .height(theme::DENSE)
            .on_press(move |press, window, cx| {
                let entries = more_entries(&job, can_repeat, &exports);
                Popups::menu_under_right(press, entries, window, cx);
            })
    });
    let (list, wanted, is_running) = (exports.clone(), job.id.clone(), is_active(job));
    let leave_words = match is_running {
        true => format!("Stop {name}"),
        false => format!("Clear {name}"),
    };
    let leave = Button::icon(id("leave"), Icon::Close, leave_words)
        .icon_size(14.0)
        .height(theme::DENSE)
        .on_press(move |_, window: &mut Window, cx: &mut App| {
            list.update(cx, |exports, cx| match is_running {
                true => exports.cancel(&wanted, window, cx),
                false => exports.clear(&wanted, cx),
            });
        });
    let warnings = job.warnings.as_deref().unwrap_or_default();
    let warning = match warnings {
        [] => None,
        [one] => Some(one.clone()),
        [first, rest @ ..] => Some(format!("{first} And {} more.", rest.len())),
    };
    let text = div()
        .flex()
        .gap(px(8.0))
        .child(words(name.clone(), theme::SMALL, theme::TEXT).font_weight(theme::MEDIUM))
        .child(match has_failed {
            true => notice_line(state.clone()).into_any_element(),
            false => words(state.clone(), theme::SMALL, theme::TEXT_2)
                .figures()
                .truncate()
                .into_any_element(),
        })
        .children(warning.map(|warning| notice_line(warning).flex_1()));
    div()
        .id(id("export"))
        .role(Role::ProgressIndicator)
        .aria_label(format!("{name}, {state}"))
        .aria_numeric_value(part_of(job).unwrap_or(0.0))
        .h(px(ROW))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(text)
                .child(progress_line(job)),
        )
        .children(show_ended)
        .children(show)
        .children(repeat)
        .children(more)
        .child(leave)
        .into_any_element()
}

impl ExportSheet {
    /// The first graphic that a video lacks, as long as the project still has it there.
    fn ended_in(&self, job: &ExportJob) -> Option<EndedGraphic> {
        let warnings = job.warnings.as_ref()?;
        let part = job.range.as_ref().map(|range| FrameRange {
            from: range.from,
            to: range.to,
        });
        let ended = ended_graphics(self.project.as_ref()?, part);
        let told = ended_sentence(&ended, self.film.fps)?;
        warnings.contains(&told).then(|| ended.into_iter().next())?
    }

    /// As many rows as the window has room for; the others are scrolled to.
    pub fn queue(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let exports = self.models.exports.read(cx);
        let mut rows: Vec<_> = exports
            .shown(cx)
            .map(|job| {
                let can_repeat = exports.can_repeat(&job.id);
                let ended = self.ended_in(job);
                let show = ended.map(|it| self.show_ended(format!("ended-{}", job.id), &it));
                row(job, can_repeat, &self.models.exports, show, window, cx)
            })
            .collect();
        if rows.is_empty() {
            return None;
        }
        rows.reverse();
        let room = f32::from(window.viewport_size().height) - SHEET;
        let list = div()
            .id("exports")
            .role(Role::List)
            .aria_label("Exports")
            .max_h(px(room.clamp(ROW, ROW * MOST_ROWS)))
            .overflow_y_scroll()
            .children(rows);
        Some(list.into_any_element())
    }
}
