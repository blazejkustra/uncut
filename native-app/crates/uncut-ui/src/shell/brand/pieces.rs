//! What the pages of Brand are made of.

use std::path::PathBuf;

use gpui::{
    AnyElement, App, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, img, px,
};
use gpui::{ObjectFit, StyledImage as _};
use gpui_kit::component::input::TextareaState;

use super::SIDE;
use crate::assets::Icon;
use crate::parts::{
    Button, Look as _, Popups, Scrollbar, bare_textarea, bottom_fade, sheet, words,
};
use crate::theme;

/// A page of the panel that scrolls.
pub fn page(
    name: &'static str,
    scroll: &ScrollHandle,
    content: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .id(name)
                .role(Role::Form)
                .aria_label(name)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(scroll)
                .px(px(SIDE))
                .pb(px(24.0))
                .flex()
                .flex_col()
                .gap(px(20.0))
                .children(content),
        )
        .child(bottom_fade(scroll, theme::PANEL))
        .child(Scrollbar::new("brand-scrollbar", scroll))
        .into_any_element()
}

/// The head of a page that was opened from a list.
pub fn back(
    title: impl Into<SharedString>,
    press: impl Fn(&mut Window, &mut App) + 'static,
    beside: Option<AnyElement>,
) -> AnyElement {
    let title = words(title.into(), theme::BODY, theme::TEXT)
        .font_weight(theme::MEDIUM)
        .truncate();
    head(title, press, beside)
}

/// The same around a name that can be changed there.
pub fn head(
    name: impl IntoElement,
    press: impl Fn(&mut Window, &mut App) + 'static,
    beside: Option<AnyElement>,
) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .pl(px(SIDE - 6.0))
        .pr(px(9.0))
        .pb(px(8.0))
        .child(
            Button::icon("back", Icon::Back, "Back to the list")
                .on_press(move |_, window, cx| press(window, cx)),
        )
        .child(div().flex_1().min_w_0().child(name))
        .children(beside)
        .into_any_element()
}

pub fn group(
    title: impl Into<SharedString>,
    beside: Option<AnyElement>,
    content: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let title = title.into();
    let head = div()
        .flex()
        .items_center()
        .justify_between()
        .min_h(px(theme::DENSE))
        .child(words(title.clone(), theme::BODY, theme::TEXT_2).font_weight(theme::MEDIUM))
        .children(beside);
    div()
        .id(title.clone())
        .role(Role::Group)
        .aria_label(title)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(head)
        .children(content)
        .into_any_element()
}

pub fn hint(text: impl Into<SharedString>) -> AnyElement {
    words(text, theme::SMALL, theme::TEXT_3)
        .whitespace_normal()
        .into_any_element()
}

/// Longer words to write, with their name above.
pub fn paper(
    name: &'static str,
    input: &Entity<TextareaState>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    use gpui::Focusable as _;
    let is_focused = input.read(cx).focus_handle(cx).is_focused(window);
    let field = bare_textarea(name, input, theme::BODY);
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(words(name, theme::SMALL, theme::TEXT_3))
        .child(
            div()
                .rounded(theme::RADIUS_CONTROL)
                .bg(theme::RAISED)
                .border_1()
                .border_color(match is_focused {
                    true => theme::CONTROL_OUTLINE,
                    false => theme::CLEAR,
                })
                .px(px(4.0))
                .py(px(2.0))
                .type_size(theme::BODY)
                .child(field),
        )
        .into_any_element()
}

/// A picture of the disk, whole, on a ground that shows it.
pub fn picture(path: PathBuf, ground: gpui::Rgba, height: f32) -> Div {
    div()
        .h(px(height))
        .p(px(8.0))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .rounded(theme::RADIUS_CONTROL)
        .bg(ground)
        .child(img(path).size_full().object_fit(ObjectFit::Contain))
}

pub fn choose_paths<T: 'static>(
    prompt: &'static str,
    folders: bool,
    then: impl FnOnce(&mut T, Vec<PathBuf>, &mut Window, &mut Context<T>) + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    #[cfg(feature = "driver")]
    if let Some(path) = std::env::var_os("UNCUT_TEST_CHOOSES") {
        cx.defer_in(window, |this, window, cx| {
            then(this, vec![path.into()], window, cx);
        });
        return;
    }
    let chosen = crate::away::choose(
        PathPromptOptions {
            files: true,
            directories: folders,
            multiple: false,
            prompt: Some(prompt.into()),
        },
        window,
        cx,
    );
    cx.spawn_in(window, async move |this, cx| {
        let Some(paths) = chosen.await else {
            return;
        };
        this.update_in(cx, |this, window, cx| then(this, paths, window, cx))
            .ok();
    })
    .detach();
}

type Run = Box<dyn FnOnce(&mut Window, &mut App)>;

struct Sure {
    title: SharedString,
    text: SharedString,
    yes: SharedString,
    run: Option<Run>,
}

impl gpui::Render for Sure {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = words(self.text.clone(), theme::BODY, theme::TEXT_2).whitespace_normal();
        let no = Button::secondary("keep", "Keep it")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let yes = Button::primary("delete", self.yes.clone()).on_press(cx.listener(
            |this, _, window, cx| {
                let run = this.run.take();
                window.defer(cx, move |window, cx| {
                    Popups::close_sheet(window, cx);
                    if let Some(run) = run {
                        run(window, cx);
                    }
                });
            },
        ));
        let buttons = vec![no.into_any_element(), yes.into_any_element()];
        sheet(self.title.clone(), 420.0, text, buttons)
    }
}

/// Asks before something goes that no undo brings back.
pub fn ask_before(
    title: impl Into<SharedString>,
    text: impl Into<SharedString>,
    yes: impl Into<SharedString>,
    run: impl FnOnce(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    use gpui::AppContext as _;
    let view = cx.new(|_| Sure {
        title: title.into(),
        text: text.into(),
        yes: yes.into(),
        run: Some(Box::new(run)),
    });
    Popups::open_sheet(view.into(), window, cx);
}
