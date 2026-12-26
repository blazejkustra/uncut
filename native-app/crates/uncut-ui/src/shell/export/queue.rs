//! The exports of this project that run, wait or have just ended.

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_protocol::{ExportJob, ExportPhase};

use super::ExportSheet;
use crate::assets::Icon;
use crate::exports::{Exports, file_name, is_active, part_of, status};
use crate::parts::{Button, Look as _, words};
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

fn row(job: &ExportJob, exports: &gpui::Entity<Exports>) -> AnyElement {
    let name: SharedString = file_name(&job.output).to_string().into();
    let state: SharedString = status(job).into();
    let ink = match job.phase {
        ExportPhase::Failed => theme::ERROR,
        _ => theme::TEXT_2,
    };
    let id = |part: &str| SharedString::from(format!("{part}-{}", job.id));
    let show = (job.phase == ExportPhase::Done).then(|| {
        let output = job.output.clone();
        Button::quiet(id("reveal"), "Show in Finder")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(move |_, _, cx| cx.reveal_path(output.as_ref()))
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
    let text = div()
        .flex()
        .gap(px(8.0))
        .child(words(name.clone(), theme::SMALL, theme::TEXT).font_weight(theme::MEDIUM))
        .child(words(state.clone(), theme::SMALL, ink).figures().truncate());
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
        .children(show)
        .child(leave)
        .into_any_element()
}

impl ExportSheet {
    /// As many rows as the window has room for; the others are scrolled to.
    pub fn queue(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let exports = self.models.exports.read(cx);
        let mut rows: Vec<_> = exports
            .shown(cx)
            .map(|job| row(job, &self.models.exports))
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
