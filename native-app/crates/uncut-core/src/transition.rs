//! What each transition does to the two clips at its cut.

use std::f64::consts::{FRAC_PI_2, TAU};

use uncut_maths::mix;
use uncut_model::Canvas;

/// How much larger the outgoing picture is at the end of a zoom.
const ZOOM: f64 = 1.2;
/// How much larger the incoming picture is at the start of a zoom out.
const ZOOM_OUT: f64 = 1.25;
/// The strongest blur of a blur transition, as a share of the canvas's height.
const BLUR: f64 = 0.02;
const BLINDS: f64 = 6.0;

/// What a transition does to one of its clips at a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitionEffect {
    pub opacity: f64,
    pub reveal: Option<Reveal>,
    /// Canvas pixels to the right.
    pub shift_x: f64,
    /// Canvas pixels down.
    pub shift_y: f64,
    /// The picture's scale about the middle of its box.
    pub zoom: f64,
    /// The sigma of a Gaussian blur in canvas pixels.
    pub blur: f64,
}

impl Default for TransitionEffect {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            reveal: None,
            shift_x: 0.0,
            shift_y: 0.0,
            zoom: 1.0,
            blur: 0.0,
        }
    }
}

/// The part of the canvas in which a clip shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reveal {
    pub shape: RevealShape,
    /// 0 shows nothing, 1 everything.
    pub share: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RevealShape {
    /// From the left edge.
    Wipe,
    /// From the right edge.
    WipeLeft,
    /// From the bottom edge.
    WipeUp,
    /// From the top edge.
    WipeDown,
    /// A circle that grows from the middle.
    Iris,
    /// Everything but a circle that shrinks to the middle.
    CircleClose,
    /// From a vertical line in the middle.
    Split,
    /// From a horizontal line in the middle.
    SplitHorizontal,
    Box,
    Diamond,
    /// From the top left corner.
    Diagonal,
    /// A hand that turns clockwise from 12.
    Clock,
    Blinds,
}

impl Reveal {
    /// How far a point of a picture is inside the edge, in pixels. Negative where nothing shows.
    pub fn distance(&self, width: f64, height: f64, x: f64, y: f64) -> f64 {
        let share = self.share;
        let (from_middle_x, from_middle_y) = (x - width / 2.0, y - height / 2.0);
        let (across, down) = (from_middle_x.abs(), from_middle_y.abs());
        let radius = libm::hypot(from_middle_x, from_middle_y);
        let half_diagonal = libm::hypot(width, height) / 2.0;
        match self.shape {
            RevealShape::Wipe => share * width - x,
            RevealShape::WipeLeft => x - (1.0 - share) * width,
            RevealShape::WipeUp => y - (1.0 - share) * height,
            RevealShape::WipeDown => share * height - y,
            RevealShape::Iris => share * half_diagonal - radius,
            RevealShape::CircleClose => radius - (1.0 - share) * half_diagonal,
            RevealShape::Split => share * width / 2.0 - across,
            RevealShape::SplitHorizontal => share * height / 2.0 - down,
            RevealShape::Box => f64::min(share * width / 2.0 - across, share * height / 2.0 - down),
            RevealShape::Diamond => {
                let inside = 2.0 * share - across / (width / 2.0) - down / (height / 2.0);
                inside / libm::hypot(2.0 / width, 2.0 / height)
            }
            RevealShape::Diagonal => {
                let inside = 2.0 * share - x / width - y / height;
                inside / libm::hypot(1.0 / width, 1.0 / height)
            }
            RevealShape::Clock => {
                radius * libm::sin(angle_to_hand(share, from_middle_x, from_middle_y))
            }
            RevealShape::Blinds => {
                let slat = height / BLINDS;
                share * slat - y.rem_euclid(slat)
            }
        }
    }
}

/// The angle from a point to the nearer edge of the part a clock's hand has passed, at most 90°.
fn angle_to_hand(share: f64, x: f64, y: f64) -> f64 {
    let point = libm::atan2(x, -y).rem_euclid(TAU);
    let hand = TAU * share;
    let angle = if point < hand {
        point.min(hand - point)
    } else {
        -(point - hand).min(TAU - point)
    };
    angle.clamp(-FRAC_PI_2, FRAC_PI_2)
}

/// How a transition moves, uncovers and colours, beside overlapping its clips.
#[derive(Default)]
struct Style {
    /// The incoming clip fades in.
    fades: bool,
    reveal: Option<RevealShape>,
    /// Where the incoming clip starts, in canvases to the right and down.
    enter: (f64, f64),
    /// Where the outgoing clip ends.
    exit: (f64, f64),
    incoming_zoom: Option<f64>,
    outgoing_zoom: Option<f64>,
    blur: f64,
    colour: Option<&'static str>,
}

/// None for `transition.cut` and for a transition Uncut doesn't know: both draw as a crossfade.
fn style_of(module: &str) -> Option<Style> {
    let plain = Style::default;
    let fade = || Style {
        fades: true,
        ..plain()
    };
    let reveal = |shape| Style {
        reveal: Some(shape),
        ..plain()
    };
    let slide = |x, y| Style {
        enter: (x, y),
        ..plain()
    };
    let push = |x: f64, y: f64| Style {
        enter: (x, y),
        exit: (-x, -y),
        ..plain()
    };
    let dip = |colour| Style {
        colour: Some(colour),
        ..plain()
    };
    Some(match module.strip_prefix("transition.")? {
        "crossfade" => fade(),
        "dip-to-black" => dip("#000000"),
        "dip-to-white" => dip("#ffffff"),
        "flash" => Style {
            fades: true,
            ..dip("#ffffff")
        },
        "blur" => Style {
            blur: BLUR,
            ..fade()
        },
        "zoom" => Style {
            outgoing_zoom: Some(ZOOM),
            ..fade()
        },
        "zoom-out" => Style {
            incoming_zoom: Some(ZOOM_OUT),
            ..fade()
        },
        "wipe" => reveal(RevealShape::Wipe),
        "wipe-left" => reveal(RevealShape::WipeLeft),
        "wipe-up" => reveal(RevealShape::WipeUp),
        "wipe-down" => reveal(RevealShape::WipeDown),
        "iris" => reveal(RevealShape::Iris),
        "circle-close" => reveal(RevealShape::CircleClose),
        "split" => reveal(RevealShape::Split),
        "split-horizontal" => reveal(RevealShape::SplitHorizontal),
        "box" => reveal(RevealShape::Box),
        "diamond" => reveal(RevealShape::Diamond),
        "diagonal" => reveal(RevealShape::Diagonal),
        "clock" => reveal(RevealShape::Clock),
        "blinds" => reveal(RevealShape::Blinds),
        "push-left" => push(1.0, 0.0),
        "push-right" => push(-1.0, 0.0),
        "push-up" => push(0.0, 1.0),
        "push-down" => push(0.0, -1.0),
        "slide-left" => slide(1.0, 0.0),
        "slide-right" => slide(-1.0, 0.0),
        "slide-up" => slide(0.0, 1.0),
        "slide-down" => slide(0.0, -1.0),
        _ => return None,
    })
}

/// The clip a transition leads into, at `share` (0 to 1) of the transition.
pub fn incoming(module: &str, share: f64, canvas: &Canvas) -> TransitionEffect {
    let left = 1.0 - share;
    let Some(style) = style_of(module) else {
        return TransitionEffect {
            opacity: share,
            ..Default::default()
        };
    };
    TransitionEffect {
        opacity: if style.fades { share } else { 1.0 },
        reveal: style.reveal.map(|shape| Reveal { shape, share }),
        shift_x: left * style.enter.0 * canvas.width,
        shift_y: left * style.enter.1 * canvas.height,
        zoom: style
            .incoming_zoom
            .map_or(1.0, |zoom| mix(zoom, 1.0, share)),
        blur: left * style.blur * canvas.height,
    }
}

/// The clip a transition leads out of, at `share` (0 to 1) of the transition.
pub fn outgoing(module: &str, share: f64, canvas: &Canvas) -> TransitionEffect {
    let style = style_of(module).unwrap_or_default();
    TransitionEffect {
        shift_x: share * style.exit.0 * canvas.width,
        shift_y: share * style.exit.1 * canvas.height,
        zoom: style
            .outgoing_zoom
            .map_or(1.0, |zoom| mix(1.0, zoom, share)),
        blur: share * style.blur * canvas.height,
        ..Default::default()
    }
}

/// The colour a dip or a flash lays over the main track.
pub fn dip_colour(module: &str) -> Option<&'static str> {
    style_of(module)?.colour
}
