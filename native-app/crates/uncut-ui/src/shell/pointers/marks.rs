//! What a pointer is drawn with: its arrow, its name and where the name goes.

use gpui::{
    AnyElement, App, Bounds, Div, InteractiveElement as _, IntoElement, ParentElement as _,
    PathBuilder, Pixels, Point, Rgba, Role, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, fill, point, px,
};

use super::{Goal, Site, Sites, Spot};
use crate::assets::Icon;
use crate::parts::{Look as _, icon};
use crate::theme::{self, Type};
use crate::timeline::lay::Lay;
use crate::timeline::paint::shaped;

pub const NAME_HIGH: f32 = 20.0;
const SMALL_HIGH: f32 = 16.0;
const PADDING: f32 = 7.0;
const ICON: f32 = 11.0;
const GAP: f32 = 3.0;
/// A helper is named after its task, which can be long.
const LONGEST: usize = 28;
/// From the tip of the arrow to the name.
const ASIDE: f32 = 10.0;
const BELOW: f32 = 12.0;

pub struct Name {
    text: SharedString,
    label: String,
    more: Option<SharedString>,
    beyond: Option<Icon>,
    size: Type,
    high: f32,
    pub width: f32,
}

impl Name {
    pub fn new(name: &str, more: usize, beyond: Option<Icon>, window: &Window) -> Self {
        let more = (more > 0).then(|| SharedString::from(format!("+{more}")));
        let text = SharedString::from(name.to_string());
        let wide = |text: &SharedString| width_of(text, theme::SMALL, window);
        let more_wide = more.as_ref().map_or(0.0, |more| GAP + wide(more));
        let icon_wide = if beyond.is_some() { ICON + GAP } else { 0.0 };
        Self {
            width: wide(&text) + more_wide + icon_wide + 2.0 * PADDING,
            label: format!("{name} works here"),
            text,
            more,
            beyond,
            size: theme::SMALL,
            high: NAME_HIGH,
        }
    }

    pub fn small(name: &str, window: &Window) -> Self {
        let text = match name.chars().count() > LONGEST {
            true => name.chars().take(LONGEST - 1).chain(['…']).collect(),
            false => name.to_string(),
        };
        let text = SharedString::from(text);
        Self {
            width: width_of(&text, theme::TINY, window) + 2.0 * PADDING,
            label: format!("{name} works here"),
            text,
            more: None,
            beyond: None,
            size: theme::TINY,
            high: SMALL_HIGH,
        }
    }

    /// Lets every click through until it is given something to do.
    pub fn pill(self, id: &str, (left, top): Spot, ink: Rgba) -> Stateful<Div> {
        let word = |text: SharedString| div().flex_none().child(text);
        div()
            .id(SharedString::from(format!("pointer-{id}")))
            .role(Role::Button)
            .aria_label(self.label)
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(self.width))
            .h(px(self.high))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(GAP))
            .rounded_full()
            .bg(ink)
            .type_size(self.size)
            .figures()
            .font_weight(theme::MEDIUM)
            .text_color(theme::ON_PRIMARY)
            .children(self.beyond.map(|face| icon(face, ICON, theme::ON_PRIMARY)))
            .child(word(self.text))
            .children(self.more.map(word))
    }
}

fn width_of(text: &SharedString, size: Type, window: &Window) -> f32 {
    let line = shaped(text, size.0, theme::MEDIUM, theme::ON_PRIMARY, window);
    f32::from(line.width()).ceil()
}

/// On which side of the tip the name is.
#[derive(Clone, Copy)]
pub struct Seat {
    waits: bool,
    pub is_left: bool,
    pub is_above: bool,
    /// No clip lies under it.
    pub is_free: bool,
}

impl Seat {
    /// Beside a clip rather than over it. With no such place it lies over one and lets the clicks
    /// through.
    pub fn find(goal: &Goal, width: f32, sites: &Sites, lay: Option<&Lay>) -> Self {
        let waits = goal.site == Site::Chat;
        let is_left = waits || goal.at.0 + ASIDE + width > sites.width;
        let usual = Self {
            waits,
            is_left,
            is_above: goal.at.1 + BELOW + NAME_HIGH > sites.height,
            is_free: true,
        };
        let Some(lay) = lay.filter(|_| goal.site == Site::Lanes) else {
            return usual;
        };
        let sides = [(false, false), (true, false), (false, true), (true, true)];
        let seats = sides.map(|(is_left, is_above)| Self {
            is_left,
            is_above,
            ..usual
        });
        let is_free = |seat: &Self| {
            let (x, y) = seat.corner(goal.at, width);
            let (x, y) = (x - lay.corner.0, y - lay.corner.1);
            let (wide, high) = lay.room;
            let fits = x >= 0.0 && x + width <= wide && y >= 0.0 && y + NAME_HIGH <= high;
            fits && lay.is_free((x, y), (width, NAME_HIGH))
        };
        let covering = Self {
            is_free: false,
            ..usual
        };
        seats.into_iter().find(is_free).unwrap_or(covering)
    }

    /// The upper left corner of a name.
    pub fn corner(&self, (x, y): Spot, width: f32) -> Spot {
        if self.waits {
            return (x - width, y);
        }
        let left = match self.is_left {
            true => x - 2.0 - width,
            false => x + ASIDE,
        };
        let top = match self.is_above {
            true => y - 2.0 - NAME_HIGH,
            false => y + BELOW,
        };
        (left, top)
    }
}

/// The stretch an agent looks at, along the upper edge of the lanes.
pub fn band(lay: &Lay, (left, right): (f32, f32), ink: Rgba) -> AnyElement {
    let paint = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        window.paint_quad(fill(area, ink));
    };
    canvas(|_, _, _| (), paint)
        .absolute()
        .left(px(lay.corner.0 + left))
        .top(px(lay.corner.1))
        .w(px(right - left))
        .h(px(2.0))
        .into_any_element()
}

pub fn arrow((x, y): Spot, scale: f32, ink: Rgba) -> impl IntoElement {
    const SHAPE: [(f32, f32); 7] = [
        (0.0, 0.0),
        (0.0, 15.0),
        (3.9, 11.4),
        (6.5, 17.2),
        (9.0, 16.1),
        (6.5, 10.5),
        (11.6, 10.3),
    ];
    let paint = move |area: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
        let at = |(x, y): (f32, f32)| area.origin + point(px(x * scale + 1.0), px(y * scale + 1.0));
        let border = theme::faded(0x000000, 0.7);
        for (path, colour) in [
            (PathBuilder::stroke(px(2.0)), border),
            (PathBuilder::fill(), ink),
        ] {
            paint_shape(path, SHAPE.map(at), colour, window);
        }
    };
    canvas(|_, _, _| (), paint)
        .absolute()
        .left(px(x - 1.0))
        .top(px(y - 1.0))
        .size(px(20.0))
}

fn paint_shape(
    mut path: PathBuilder,
    corners: [Point<Pixels>; 7],
    colour: Rgba,
    window: &mut Window,
) {
    path.move_to(corners[0]);
    for corner in &corners[1..] {
        path.line_to(*corner);
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}
