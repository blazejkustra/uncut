//! What a timeline lost on its way to another editor or from it.

use gpui::{
    App, AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use crate::parts::{Button, Popups, sheet, words};
use crate::theme;

const WIDTH: f32 = 520.0;
const TALLEST: f32 = 320.0;

pub fn summary(done: &str, lost: &[String]) -> String {
    match lost {
        [] => done.to_string(),
        [_] => format!("{done} 1 thing didn't carry over."),
        many => format!("{done} {} things didn't carry over.", many.len()),
    }
}

struct LeftOut {
    title: SharedString,
    lost: Vec<SharedString>,
}

pub fn open(name: &str, lost: &[String], window: &mut Window, cx: &mut App) {
    list(format!("What {name} leaves out"), lost, window, cx);
}

pub fn list(
    title: impl Into<SharedString>,
    lines: &[String],
    window: &mut Window,
    cx: &mut App,
) {
    let view = cx.new(|_| LeftOut {
        title: title.into(),
        lost: lines.iter().map(SharedString::from).collect(),
    });
    Popups::open_sheet(view.into(), window, cx);
}

impl Render for LeftOut {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let lines = self.lost.iter().enumerate().map(|(index, line)| {
            div()
                .id(index)
                .role(Role::ListItem)
                .aria_label(line.clone())
                .child(words(line.clone(), theme::BODY, theme::TEXT).whitespace_normal())
        });
        let list = div()
            .id("left-out")
            .role(Role::List)
            .aria_label(self.title.clone())
            .max_h(px(TALLEST))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(lines);
        let close = Button::primary("done", "Done")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        sheet(
            self.title.clone(),
            WIDTH,
            list,
            vec![close.into_any_element()],
        )
    }
}
