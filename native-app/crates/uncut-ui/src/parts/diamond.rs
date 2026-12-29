use std::rc::Rc;

use gpui::accesskit::Toggled;
use gpui::{
    App, Bounds, ClickEvent, ElementId, FillOptions, FillRule, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, PathBuilder, PathStyle, Pixels, Point,
    RenderOnce, Rgba, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    canvas, div, point, px,
};

use super::{Run, Tip, ring};
use crate::theme;

/// Whether a value has keys, and one right here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyed {
    No,
    Elsewhere,
    Here,
}

fn corners(middle: Point<Pixels>, half: Pixels) -> [Point<Pixels>; 4] {
    [
        point(middle.x, middle.y - half),
        point(middle.x + half, middle.y),
        point(middle.x, middle.y + half),
        point(middle.x - half, middle.y),
    ]
}

fn paint_shape(points: &[Point<Pixels>], builder: PathBuilder, colour: Rgba, window: &mut Window) {
    let mut path = builder;
    path.move_to(points[0]);
    for point in &points[1..] {
        path.line_to(*point);
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

pub fn paint_diamond(
    middle: Point<Pixels>,
    half: f32,
    keyed: Keyed,
    colour: Rgba,
    window: &mut Window,
) {
    let all = corners(middle, px(half));
    match keyed {
        Keyed::Here => paint_shape(&all, PathBuilder::fill(), colour, window),
        Keyed::Elsewhere => paint_shape(
            &[all[0], all[2], all[3]],
            PathBuilder::fill(),
            colour,
            window,
        ),
        Keyed::No => {}
    }
    if keyed != Keyed::Here {
        paint_shape(&all, PathBuilder::stroke(px(1.25)), colour, window);
    }
}

/// Many full ones of a size, drawn as one shape.
pub fn paint_diamonds(middles: &[Point<Pixels>], half: f32, colour: Rgba, window: &mut Window) {
    if middles.is_empty() {
        return;
    }
    let mut path = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }));
    for middle in middles {
        path.add_polygon(&corners(*middle, px(half)), true);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

/// The key of a value at the playhead: press to add one or to take it away.
#[derive(IntoElement)]
pub struct Diamond {
    id: ElementId,
    name: SharedString,
    keyed: Keyed,
    on_press: Run,
}

impl Diamond {
    pub fn new(
        id: impl Into<ElementId>,
        name: impl std::fmt::Display,
        keyed: Keyed,
        on_press: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        let name = match keyed {
            Keyed::Here => format!("Remove the key of {name}"),
            _ => format!("Add a key for {name}"),
        };
        Self {
            id: id.into(),
            name: name.into(),
            keyed,
            on_press: Rc::new(on_press),
        }
    }
}

impl RenderOnce for Diamond {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (keyed, press) = (self.keyed, self.on_press);
        let colour = match keyed {
            Keyed::No => theme::CONTROL_OUTLINE,
            _ => theme::ACCENT,
        };
        let shape = canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                paint_diamond(bounds.center(), 4.5, keyed, colour, window);
            },
        );
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.name.clone())
            .aria_toggled(match keyed {
                Keyed::Here => Toggled::True,
                Keyed::Elsewhere => Toggled::Mixed,
                Keyed::No => Toggled::False,
            })
            .tab_index(0)
            .flex_none()
            .size(px(16.0))
            .rounded(px(4.0))
            .cursor_pointer()
            .hover(|style| style.bg(theme::HOVER))
            .focus_visible(ring)
            .tooltip(Tip::view(self.name, SharedString::default(), None))
            .tooltip_show_delay(theme::TOOLTIP_AFTER)
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_: &ClickEvent, window, cx| {
                cx.stop_propagation();
                press(window, cx);
            })
            .child(shape.size_full())
    }
}
