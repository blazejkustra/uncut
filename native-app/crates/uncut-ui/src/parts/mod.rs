//! The controls every panel is made of.

mod button;
mod colour;
mod diamond;
mod fader;
mod hold;
mod menu;
mod number_field;
mod scroll;
mod segments;
mod select;
mod sheet;
mod slider;
mod switch;
mod text_field;
mod toast;

use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use gpui::{
    AnyElement, AnyView, App, AppContext as _, BoxShadow, Context, Div, ElementId, FontFeatures,
    InteractiveElement as _, IntoElement, MouseButton, ObjectFit, ParentElement as _, Render,
    RenderImage, Rgba, Role, SharedString, Stateful, StatefulInteractiveElement as _,
    StyleRefinement, Styled, StyledImage as _, Svg, Window, div, img, point, px, svg,
};
use gpui_kit::base::SelectableText;

pub use button::{Button, Press};
pub use colour::{ColourField, Named, Paint, parse_hex};
pub use diamond::{Diamond, Keyed, paint_diamonds};
pub use fader::{Fader, level_y};
pub use hold::{give_up_hold, hold, release_hold};
pub use menu::{Entry, Item};
pub use number_field::{Change, NumberField};
pub use scroll::{Scrollbar, bottom_fade};
pub use segments::Segments;
pub use select::Select;
pub use sheet::{Popups, go_home, leave_after_click, popups, sheet, sheet_with};
pub use slider::Slider;
pub use switch::Switch;
pub use text_field::{TextField, bare_input};
pub use toast::{Toast, Toasts};

use crate::assets::Icon;
use crate::menus::open_text_menu;
use crate::theme::{self, Type};

pub type Run = Rc<dyn Fn(&mut Window, &mut App)>;

pub trait Look: Styled + Sized {
    fn type_size(self, size: Type) -> Self {
        self.text_size(px(size.0)).line_height(px(size.1))
    }

    /// Digits of one width, for times, sizes and values.
    fn figures(self) -> Self {
        self.font_features(figures())
    }

    fn popover(self) -> Self {
        self.bg(theme::POPOVER)
            .border_1()
            .border_color(theme::BORDER)
            .shadow(vec![shadow(8.0, 24.0, 0.45)])
    }
}

impl<T: Styled> Look for T {}

pub fn figures() -> FontFeatures {
    static FIGURES: LazyLock<FontFeatures> =
        LazyLock::new(|| FontFeatures(Arc::new(vec![("tnum".to_string(), 1)])));
    FIGURES.clone()
}

pub fn shadow(down: f32, blur: f32, alpha: f32) -> BoxShadow {
    BoxShadow {
        color: theme::faded(0x000000, alpha).into(),
        offset: point(px(0.0), px(down)),
        blur_radius: px(blur),
        spread_radius: px(0.0),
        inset: false,
    }
}

/// The ring of keyboard focus: 2 points of accent, 2 points outside.
pub fn ring(style: StyleRefinement) -> StyleRefinement {
    let band = |colour: Rgba, spread: f32| BoxShadow {
        color: colour.into(),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(0.0),
        spread_radius: px(spread),
        inset: false,
    };
    style.shadow(vec![band(theme::ACCENT, 4.0), band(theme::PANEL, 2.0)])
}

pub fn icon(icon: Icon, size: f32, colour: Rgba) -> Svg {
    svg()
        .path(icon.path())
        .size(px(size))
        .flex_none()
        .text_color(colour)
}

pub fn words(text: impl Into<SharedString>, size: Type, colour: Rgba) -> Div {
    div()
        .type_size(size)
        .text_color(colour)
        .whitespace_nowrap()
        .child(text.into())
}

/// Text that wraps, and can be selected and copied.
pub fn readable(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    size: Type,
    colour: Rgba,
) -> Stateful<Div> {
    let id = id.into();
    div()
        .id(id.clone())
        .type_size(size)
        .text_color(colour)
        .whitespace_normal()
        .min_w_0()
        .cursor_text()
        .on_mouse_down(MouseButton::Right, open_text_menu)
        .child(SelectableText::new(id, text))
}

/// A sentence that wraps, and that a screen reader reads.
pub fn sentence(text: impl Into<SharedString>, size: Type, colour: Rgba) -> Stateful<Div> {
    let text = text.into();
    words(text.clone(), size, colour)
        .whitespace_normal()
        .id(text.clone())
        .role(Role::Note)
        .aria_label(text)
}

/// Stands in the middle of an empty panel: what is so, and what to do about it.
pub fn nothing(title: impl Into<SharedString>, next: impl Into<SharedString>) -> Stateful<Div> {
    let (title, next) = (title.into(), next.into());
    let line = |text: SharedString, colour| {
        words(text, theme::BODY, colour)
            .whitespace_normal()
            .text_center()
    };
    div()
        .id("nothing")
        .role(Role::Status)
        .aria_label(format!("{title}. {next}"))
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .px(px(24.0))
        .child(line(title, theme::TEXT_2).font_weight(theme::MEDIUM))
        .child(line(next, theme::TEXT_3))
}

/// A picture with the corners of a clip, cut to its place.
pub fn thumbnail(picture: Arc<RenderImage>, width: f32, height: f32) -> AnyElement {
    img(picture)
        .w(px(width))
        .h(px(height))
        .flex_none()
        .rounded(theme::RADIUS_CLIP)
        .object_fit(ObjectFit::Cover)
        .into_any_element()
}

/// Fills the element it is absolute in.
pub fn filling() -> StyleRefinement {
    StyleRefinement::default().absolute().inset_0().size_full()
}

/// A view that is drawn again only when it changed. GPUI leaves such views out of the
/// accessibility tree, so with VoiceOver on they are drawn every time.
///
/// GPUI also draws everything inside such a view when it changes, so a view made of kept views
/// must not be kept itself.
pub fn kept<T: gpui::Render>(
    view: &gpui::Entity<T>,
    place: StyleRefinement,
    window: &Window,
) -> AnyElement {
    if !window.is_a11y_active() {
        return view.clone().cached(place).into_any_element();
    }
    let mut around = div();
    *around.style() = place;
    around.child(view.clone()).into_any_element()
}

pub struct Tip {
    name: SharedString,
    key: SharedString,
    reason: Option<SharedString>,
}

impl Tip {
    pub fn view(
        name: SharedString,
        key: SharedString,
        reason: Option<SharedString>,
    ) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |_, cx| {
            let tip = Self {
                name: name.clone(),
                key: key.clone(),
                reason: reason.clone(),
            };
            cx.new(|_| tip).into()
        }
    }
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let line =
            div()
                .flex()
                .gap(px(8.0))
                .child(words(self.name.clone(), theme::SMALL, theme::TEXT));
        let line = match self.key.is_empty() {
            true => line,
            false => line.child(words(self.key.clone(), theme::SMALL, theme::TEXT_2)),
        };
        div()
            .popover()
            .max_w(px(260.0))
            .rounded(theme::RADIUS_CONTROL)
            .px(px(8.0))
            .py(px(4.0))
            .child(line)
            .children(
                self.reason
                    .clone()
                    .map(|reason| words(reason, theme::SMALL, theme::TEXT_2).whitespace_normal()),
            )
    }
}
