//! The graphs in the panels of the Mixer.

use std::rc::Rc;

use gpui::{
    App, Bounds, CursorStyle, DispatchPhase, Div, Entity, HitboxBehavior, InteractiveElement as _,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    PathBuilder, Pixels, Point, Rgba, Role, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, canvas, div, fill, point, px, size,
};
use uncut_model::ModuleUse;

use super::response::{Squeeze, bands_of, number_of, response};
use crate::parts::{Look as _, hold, release_hold, words};
use crate::theme;
use crate::values::Keep;
use crate::values::effects::{EQUALISER, Param};

const HEIGHT: f32 = 112.0;
const HZ: (f64, f64) = (20.0, 20_000.0);
const MOST_DB: f64 = 18.0;
/// The room above and below the loudest of a graph.
const MARGIN: f32 = 6.0;
const KNOB: f32 = 14.0;

/// What a knob of the equaliser moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knob {
    hz: &'static Param,
    db: Option<&'static Param>,
}

fn param(key: &str) -> Option<&'static Param> {
    EQUALISER.params.iter().find(|it| it.key == key)
}

fn knobs(used: &ModuleUse) -> Vec<Knob> {
    let all = [
        ("lowCutHz", None),
        ("lowHz", Some("lowGainDb")),
        ("midHz", Some("midGainDb")),
        ("highHz", Some("highGainDb")),
        ("highCutHz", None),
    ];
    let has = |key: &str| used.params.as_ref().is_some_and(|it| it.contains_key(key));
    let shown = all.into_iter().filter(|(hz, db)| db.is_some() || has(hz));
    let knobs = shown.filter_map(|(hz, db)| {
        Some(Knob {
            hz: param(hz)?,
            db: db.and_then(param),
        })
    });
    knobs.collect()
}

fn x_of(bounds: Bounds<Pixels>, hz: f64) -> Pixels {
    let part = (hz / HZ.0).log10() / (HZ.1 / HZ.0).log10();
    bounds.left() + bounds.size.width * part as f32
}

fn hz_at(bounds: Bounds<Pixels>, x: Pixels) -> f64 {
    let part = f64::from((x - bounds.left()) / bounds.size.width).clamp(0.0, 1.0);
    let hz = HZ.0 * (HZ.1 / HZ.0).powf(part);
    let step = match hz {
        hz if hz < 100.0 => 1.0,
        hz if hz < 1000.0 => 5.0,
        hz if hz < 10_000.0 => 50.0,
        _ => 100.0,
    };
    (hz / step).round() * step
}

fn half(bounds: Bounds<Pixels>) -> Pixels {
    bounds.size.height / 2.0 - px(MARGIN)
}

fn y_of(bounds: Bounds<Pixels>, db: f64) -> Pixels {
    bounds.center().y - half(bounds) * (db / MOST_DB).clamp(-1.0, 1.0) as f32
}

fn db_at(bounds: Bounds<Pixels>, y: Pixels) -> f64 {
    let db = f64::from((bounds.center().y - y) / half(bounds)) * MOST_DB;
    ((db * 2.0).round() / 2.0).clamp(-MOST_DB, MOST_DB)
}

pub fn line(points: &[Point<Pixels>], width: f32, colour: Rgba, window: &mut Window) {
    let mut path = PathBuilder::stroke(px(width));
    path.add_polygon(points, false);
    if let Ok(path) = path.build() {
        window.paint_path(path, colour);
    }
}

fn ground(bounds: Bounds<Pixels>, window: &mut Window) {
    window.paint_quad(fill(bounds, theme::LANE).corner_radii(theme::RADIUS_CONTROL));
}

fn rule(from: Point<Pixels>, length: gpui::Size<Pixels>, window: &mut Window) {
    window.paint_quad(fill(Bounds::new(from, length), theme::HAIRLINE));
}

fn tick(text: &'static str, left: f32, top: f32) -> impl IntoElement {
    words(text, theme::TINY, theme::TEXT_3)
        .figures()
        .absolute()
        .left(gpui::relative(left))
        .top(gpui::relative(top))
        .ml(px(3.0))
}

fn paint_response(bounds: Bounds<Pixels>, used: &ModuleUse, is_off: bool, window: &mut Window) {
    ground(bounds, window);
    let upright = size(px(1.0), bounds.size.height);
    for hz in [100.0, 1000.0, 10_000.0] {
        rule(point(x_of(bounds, hz), bounds.top()), upright, window);
    }
    let level = size(bounds.size.width, px(1.0));
    for db in [-12.0, 0.0, 12.0] {
        rule(point(bounds.left(), y_of(bounds, db)), level, window);
    }
    let bands = bands_of(used);
    let steps = (f32::from(bounds.size.width) / 2.0) as usize;
    let points = (0..=steps).map(|step| {
        let x = bounds.left() + px(step as f32 * 2.0);
        let part = step as f64 / steps as f64;
        let hz = HZ.0 * (HZ.1 / HZ.0).powf(part);
        point(x, y_of(bounds, response(&bands, hz)))
    });
    let points: Vec<_> = points.collect();
    let ink = if is_off {
        theme::DISABLED
    } else {
        theme::ACCENT
    };
    line(&points, 1.5, ink, window);
}

type Moved = [Option<(&'static Param, f64)>; 2];
type OnMove = Rc<dyn Fn(Moved, Keep, &mut Window, &mut App)>;

/// The knob being dragged, and from where on it.
pub type HeldKnob = Entity<Option<(usize, Point<Pixels>)>>;

fn middle(bounds: Bounds<Pixels>, used: &ModuleUse, knob: &Knob) -> Point<Pixels> {
    let hz = number_of(used, knob.hz);
    let db = match knob.db {
        Some(db) => number_of(used, db),
        None => response(&bands_of(used), hz),
    };
    point(x_of(bounds, hz), y_of(bounds, db))
}

fn framed(name: &'static str) -> Stateful<Div> {
    div()
        .id(name)
        .role(Role::Image)
        .aria_label(name)
        .relative()
        .flex_none()
        .w_full()
        .h(px(HEIGHT))
}

/// The curve of an equaliser, with a knob on each band when it can be changed.
pub fn equaliser(
    used: &ModuleUse,
    held: HeldKnob,
    on_move: impl Fn(Moved, Keep, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_move: OnMove = Rc::new(on_move);
    let is_off = used.bypass == Some(true);
    let used = used.clone();
    let knobs = knobs(&used);
    let drawn = canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, window, _| {
            paint_response(bounds, &used, is_off, window);
            let places: Vec<_> = knobs.iter().map(|it| middle(bounds, &used, it)).collect();
            for place in &places {
                let ball = Bounds::centered_at(*place, size(px(KNOB), px(KNOB)));
                window.paint_quad(fill(ball, theme::TEXT).corner_radii(px(KNOB / 2.0)));
            }
            let is_near = move |at: Point<Pixels>, place: &Point<Pixels>| {
                (at.x - place.x).abs() < px(9.0) && (at.y - place.y).abs() < px(9.0)
            };
            let pointer = window.mouse_position();
            if places.iter().any(|it| is_near(pointer, it)) {
                window.set_cursor_style(CursorStyle::PointingHand, &hitbox);
            }
            let values = move |knob: Knob, at: Point<Pixels>| {
                let limit = |param: &Param, now: f64| now.clamp(param.range.0, param.range.1);
                let hz = Some((knob.hz, limit(knob.hz, hz_at(bounds, at.x))));
                [hz, knob.db.map(|db| (db, limit(db, db_at(bounds, at.y))))]
            };
            let (pressed, back) = (held.clone(), on_move.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                let is_here = phase == DispatchPhase::Bubble && hitbox.is_hovered(window);
                if !is_here || event.button != MouseButton::Left {
                    return;
                }
                let found = places.iter().rposition(|it| is_near(event.position, it));
                let Some(index) = found else { return };
                window.prevent_default();
                cx.stop_propagation();
                let beside = places[index] - event.position;
                pressed.update(cx, |it, _| *it = Some((index, beside)));
                let (held, back) = (pressed.clone(), back.clone());
                let give_up = move |window: &mut Window, cx: &mut App| {
                    held.update(cx, |it, _| *it = None);
                    back([None, None], Keep::Nothing, window, cx);
                };
                hold(give_up, cx);
            });
            let (moved, slide, moving) = (held.clone(), on_move.clone(), knobs.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                let Some((index, beside)) = *moved.read(cx) else {
                    return;
                };
                if phase == DispatchPhase::Capture && index < moving.len() {
                    let to = values(moving[index], event.position + beside);
                    slide(to, Keep::Draft, window, cx);
                }
            });
            let (dropped, rest) = (held, on_move);
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let Some((index, beside)) = dropped.update(cx, |it, _| it.take()) else {
                    return;
                };
                release_hold(cx);
                if let Some(knob) = knobs.get(index) {
                    let to = values(*knob, event.position + beside);
                    rest(to, Keep::Edit, window, cx);
                }
            });
        },
    );
    framed("Curve of the EQ")
        .child(drawn.absolute().inset_0().size_full())
        .child(tick("100", 0.233, 0.85))
        .child(tick("1k", 0.566, 0.85))
        .child(tick("10k", 0.9, 0.85))
}

const LEVELS: (f64, f64) = (-60.0, 0.0);

/// What comes out of a compressor for what goes in.
pub fn compressor(used: &ModuleUse) -> impl IntoElement + use<> {
    let is_off = used.bypass == Some(true);
    let squeeze = Squeeze::of(used);
    let drawn = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            ground(bounds, window);
            let part = |db: f64| ((db - LEVELS.0) / (LEVELS.1 - LEVELS.0)).clamp(0.0, 1.0) as f32;
            let inner = px(MARGIN);
            let run = bounds.size.height - inner * 2.0;
            let x = |db: f64| bounds.left() + bounds.size.width * part(db);
            let y = |db: f64| bounds.bottom() - inner - run * part(db);
            let upright = size(px(1.0), bounds.size.height);
            for db in [-48.0, -36.0, -24.0, -12.0] {
                rule(point(x(db), bounds.top()), upright, window);
            }
            let straight = [point(x(-60.0), y(-60.0)), point(x(0.0), y(0.0))];
            line(&straight, 1.0, theme::BORDER_STRONG, window);
            let threshold = Bounds::new(point(x(squeeze.threshold), bounds.top()), upright);
            window.paint_quad(fill(threshold, theme::CONTROL_OUTLINE));
            let levels = [-60.0, squeeze.threshold, 0.0];
            let points = levels.map(|db| point(x(db), y(squeeze.out(db))));
            let ink = if is_off {
                theme::DISABLED
            } else {
                theme::ACCENT
            };
            line(&points, 1.5, ink, window);
        },
    );
    framed("Curve of the compressor")
        .child(drawn.absolute().inset_0().size_full())
        .child(tick("\u{2212}48", 0.2, 0.85))
        .child(tick("\u{2212}24 dB in", 0.6, 0.85))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uncut_model::JsonField as _;

    #[test]
    fn a_place_in_the_graph_and_its_numbers_agree() {
        let bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(276.0), px(112.0)));
        for hz in [50.0, 440.0, 3500.0] {
            assert!((hz_at(bounds, x_of(bounds, hz)) - hz).abs() <= hz * 0.01);
        }
        for db in [-12.0, 0.0, 6.5] {
            assert_eq!(db_at(bounds, y_of(bounds, db)), db);
        }
    }

    #[test]
    fn a_cut_has_a_knob_only_when_it_is_on() {
        let flat = ModuleUse::new("audio.eq".to_string());
        assert_eq!(knobs(&flat).len(), 3);
        let cut = json!({ "module": "audio.eq", "params": { "lowCutHz": 80 } });
        assert_eq!(knobs(&ModuleUse::from_value(cut).unwrap()).len(), 4);
    }
}
