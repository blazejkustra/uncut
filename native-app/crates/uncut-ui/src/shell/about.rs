use gpui::{
    AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _, Window, div, px,
};
use uncut_core::release::{Channel, VERSION};

use crate::parts::{Button, Popups, sheet, words};
use crate::theme;

struct About;

pub fn open(window: &mut Window, cx: &mut gpui::App) {
    let view = cx.new(|_| About);
    Popups::open_sheet(view.into(), window, cx);
}

impl Render for About {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let version = format!("Version {}", VERSION);
        let text = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(words(version, theme::BODY, theme::TEXT_2))
            .child(words(
                "Set in Inter, under the SIL Open Font License.",
                theme::SMALL,
                theme::TEXT_3,
            ));
        let done = Button::secondary("done", "Done")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        sheet(
            Channel::own().product(),
            320.0,
            text,
            vec![done.into_any_element()],
        )
    }
}
