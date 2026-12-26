use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, DispatchPhase, ElementId, InteractiveElement as _, IntoElement,
    ListState, ParentElement as _, Pixels, RenderOnce, ScrollEvent, ScrollHandle, Styled as _,
    Task, Window, canvas, div, fill, linear_color_stop, linear_gradient, point, px, size,
};

use crate::theme;

const FADE: f32 = 28.0;
/// The thumb goes this long after the last turn of the wheel.
const RESTS_AFTER: Duration = Duration::from_millis(900);
/// The pointer this near to the edge shows it too.
const EDGE: f32 = 14.0;

/// How far a view goes on beyond what shows, and how far it is scrolled down.
type Reach = Rc<dyn Fn() -> (Pixels, Pixels)>;

/// A thin thumb over the right edge of a view that doesn't fit, while it is scrolled.
#[derive(IntoElement)]
pub struct Scrollbar {
    id: ElementId,
    reach: Reach,
}

impl Scrollbar {
    pub fn new(id: impl Into<ElementId>, handle: &ScrollHandle) -> Self {
        let handle = handle.clone();
        Self {
            id: id.into(),
            reach: Rc::new(move || (handle.max_offset().y, -handle.offset().y)),
        }
    }

    pub fn of_list(id: impl Into<ElementId>, list: &ListState) -> Self {
        let list = list.clone();
        Self {
            id: id.into(),
            reach: Rc::new(move || {
                let down = -list.scroll_px_offset_for_scrollbar().y;
                (list.max_offset_for_scrollbar().y, down)
            }),
        }
    }
}

#[derive(Default)]
struct Turning {
    rests: Option<Task<()>>,
}

impl Turning {
    fn turn(&mut self, cx: &mut Context<Self>) {
        self.rests = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESTS_AFTER).await;
            this.update(cx, |this, cx| {
                this.rests = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }
}

fn paint_thumb(bounds: Bounds<Pixels>, (rest, down): (Pixels, Pixels), window: &mut Window) {
    if rest <= px(0.0) {
        return;
    }
    let view = bounds.size.height;
    let length = (view * (view / (view + rest))).max(px(24.0));
    let top = (view - length) * (down / rest).clamp(0.0, 1.0);
    let thumb = Bounds::new(
        point(bounds.right() - px(8.0), bounds.top() + top),
        size(px(6.0), length),
    );
    window.paint_quad(fill(thumb, theme::faded(0xffffff, 0.22)).corner_radii(px(3.0)));
}

impl RenderOnce for Scrollbar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let turning = window.use_keyed_state(self.id.clone(), cx, |_, _| Turning::default());
        let shows = turning.read(cx).rests.is_some();
        let reach = self.reach;
        let thumb = canvas(
            |_, _, _| (),
            move |bounds, (), window, _| paint_thumb(bounds, reach(), window),
        );
        let edge = div()
            .id(self.id)
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .w(px(EDGE))
            .opacity(if shows { 1.0 } else { 0.0 })
            .hover(|style| style.opacity(1.0))
            .child(thumb.size_full());
        let listens = canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && bounds.contains(&event.position) {
                        turning.update(cx, Turning::turn);
                    }
                });
            },
        );
        div()
            .absolute()
            .inset_0()
            .child(listens.absolute().inset_0())
            .child(edge)
    }
}

/// What goes on under the lower edge fades into the ground.
pub fn bottom_fade(handle: &ScrollHandle, ground: gpui::Rgba) -> impl IntoElement + use<> {
    let handle = handle.clone();
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            let rest = handle.max_offset().y + handle.offset().y;
            if rest <= px(1.0) {
                return;
            }
            let height = px(FADE).min(rest);
            let place = Bounds::new(
                point(bounds.left(), bounds.bottom() - height),
                size(bounds.size.width, height),
            );
            let clear = gpui::Rgba { a: 0.0, ..ground };
            let fade = linear_gradient(
                180.0,
                linear_color_stop(clear, 0.0),
                linear_color_stop(ground, 1.0),
            );
            window.paint_quad(fill(place, fade));
        },
    )
    .absolute()
    .inset_0()
}
