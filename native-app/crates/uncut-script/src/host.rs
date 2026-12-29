//! What the library asks of Rust.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;

use rquickjs::function::Func;
use rquickjs::{Ctx, Exception, Object, Value};
use uncut_maths::Spring;
use uncut_scene::{GlobeView, Resolver, TextNode};
use unicode_segmentation::UnicodeSegmentation as _;

use crate::color::mixed;
use crate::decode::Decoder;
use crate::error::Fault;
use crate::script::{SharedResolver, Surroundings};

const MOST_LETTERS: usize = 10_000;
const MOST_POINTS: usize = 5_000;
const LARGEST_SIZE: f64 = 4_000.0;

/// The seconds of the moment that is being drawn.
pub(crate) type Clock = Rc<Cell<f64>>;

pub(crate) fn install(ctx: &Ctx, resolver: &SharedResolver, clock: &Clock) -> rquickjs::Result<()> {
    let host = Object::new(ctx.clone())?;
    host.set("graphemes", Func::from(graphemes))?;
    host.set("mixColor", Func::from(mix_color))?;
    host.set("spring", Func::from(spring))?;
    let own = Rc::clone(resolver);
    let measure = move |ctx, node| measure(&ctx, &node, &own);
    host.set("measure", Func::from(measure))?;
    let own = Rc::clone(resolver);
    let points = move |ctx, node, count, seed| text_points(&ctx, &node, (count, seed), &own);
    host.set("textPoints", Func::from(points))?;
    let own = Rc::clone(clock);
    let place = move |globe, place| globe_point(globe, place, own.get());
    host.set("globePoint", Func::from(place))?;
    ctx.globals().set("__host", host)
}

fn graphemes(text: String) -> Vec<String> {
    text.graphemes(true).map(str::to_owned).collect()
}

fn mix_color(ctx: Ctx, from: String, to: String, share: f64) -> rquickjs::Result<String> {
    mixed(&from, &to, share)
        .map_err(|message| Exception::throw_type(&ctx, &format!("mix: {message}")))
}

fn spring(seconds: f64, stiffness: f64, damping: f64, mass: f64, velocity: f64) -> f64 {
    let spring = Spring {
        stiffness,
        damping,
        mass,
        velocity,
    };
    spring.value_at(seconds)
}

/// Where a place with a height above the ground is seen, from the globe's middle, and how much it
/// faces the viewer. Without a time of its own the globe has turned until now.
fn globe_point(globe: Vec<f64>, place: Vec<f64>, now: f64) -> Vec<f64> {
    let ([radius, rotation, speed, tilt, time], [latitude, longitude, lift]) =
        (&globe[..], &place[..])
    else {
        return vec![0.0; 3];
    };
    let seconds = if time.is_finite() { *time } else { now };
    let view = GlobeView {
        radius: *radius,
        rotation: rotation + speed * seconds,
        tilt: *tilt,
    };
    let seen = view.point([*latitude, *longitude], *lift);
    vec![seen.x, seen.y, seen.front]
}

/// Width, height, lines, baseline, height of small letters and of capitals.
fn measure<'js>(
    ctx: &Ctx<'js>,
    node: &Value<'js>,
    resolver: &RefCell<Resolver>,
) -> rquickjs::Result<Vec<f64>> {
    let mut resolver = resolver.borrow_mut();
    let text = text_of(ctx, node, &mut resolver, "measure")?;
    let laid = resolver.lay_out(&text);
    let heights = resolver.letter_heights(&text);
    let baseline = laid.lines.first().map_or(0.0, |line| line.baseline);
    Ok(vec![
        laid.size[0],
        laid.size[1],
        laid.lines.len() as f64,
        baseline,
        heights.small,
        heights.capital,
    ])
}

fn text_points<'js>(
    ctx: &Ctx<'js>,
    node: &Value<'js>,
    (count, seed): (f64, u32),
    resolver: &RefCell<Resolver>,
) -> rquickjs::Result<Vec<Vec<f64>>> {
    let mut resolver = resolver.borrow_mut();
    let text = text_of(ctx, node, &mut resolver, "textPoints")?;
    if count > MOST_POINTS as f64 {
        let message = format!("textPoints gives at most {MOST_POINTS} points, got {count}");
        return Err(Exception::throw_range(ctx, &message));
    }
    let points = resolver.points_in(&text, count.max(0.0) as usize, seed);
    Ok(points.into_iter().map(Vec::from).collect())
}

fn text_of<'js>(
    ctx: &Ctx<'js>,
    node: &Value<'js>,
    resolver: &mut Resolver,
    asked: &str,
) -> rquickjs::Result<TextNode> {
    let refuse = |message: String| Exception::throw_type(ctx, &format!("{asked}: {message}"));
    let around = Surroundings::nowhere();
    let mut decoder = Decoder::new(ctx, &around, resolver, (0.0, 0.0))?;
    let text = decoder
        .text(node)
        .map_err(|fault: Fault| refuse(fault.to_string()))?;
    if text.text.chars().count() > MOST_LETTERS {
        return Err(refuse(format!("the text has over {MOST_LETTERS} letters")));
    }
    if text.style.size > LARGEST_SIZE {
        return Err(refuse(format!("the size is over {LARGEST_SIZE} pixels")));
    }
    Ok(text)
}

impl Surroundings {
    fn nowhere() -> Self {
        Self {
            folder: crate::Folder::new(std::path::PathBuf::new()),
            media: Rc::new(BTreeSet::new()),
            components: None,
        }
    }
}
