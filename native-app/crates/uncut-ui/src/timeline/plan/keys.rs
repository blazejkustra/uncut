//! Edits of the keys of a curve.

use serde_json::Value as Json;
use uncut_core::keys::KeyProperty;
use uncut_core::plan::{keys_field, keys_of};
use uncut_model::{GainKey, JsonField as _, KeyEase, Keyframe, RampEase, SpeedKey};

use super::super::board::{Board, Clip};
use super::super::curves::{Curve, Knot, ramp_ease};
use super::boxes::{with_key, with_scaling_box, without_key};
use super::item::{one, set_item};
use super::speed::{set_speed, set_speed_keys};
use super::{Planned, placed};

fn found<'a>(board: &'a Board, id: &str) -> Result<&'a Clip, String> {
    Ok(board.at(placed(board, id)?))
}

fn frame_in(clip: &Clip, frame: f64) -> f64 {
    frame.round().clamp(0.0, clip.duration - 1.0)
}

/// The keys of the other properties stay, also those on the same frames.
fn with_knots(keys: &[Keyframe], property: KeyProperty, knots: &[Knot]) -> Vec<Keyframe> {
    let frames: Vec<f64> = keys.iter().map(|key| key.frame).collect();
    let mut keys = keys.to_vec();
    for frame in frames {
        keys = without_key(&keys, property, frame);
    }
    for knot in knots {
        let is_new = keys.iter().all(|key| key.frame != knot.frame);
        keys = with_key(&keys, property, knot.frame, knot.value);
        let key = keys.iter_mut().find(|key| key.frame == knot.frame);
        if let Some(key) = key.filter(|_| is_new) {
            key.ease = Some(knot.ease).filter(|ease| *ease != KeyEase::Linear);
        }
    }
    keys
}

fn write(
    board: &Board,
    clip: &Clip,
    curve: Curve,
    mut knots: Vec<Knot>,
    summary: String,
) -> Planned {
    knots.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let id = clip.id();
    match curve {
        Curve::Key(property) => {
            let keys = with_knots(keys_of(&clip.item), property, &knots);
            let set = [keys_field(keys)].into_iter().collect();
            set_item(board, id, with_scaling_box(board, clip, set), summary)
        }
        Curve::Volume => {
            let own = clip.item.gain_db.unwrap_or(0.0);
            let keys = knots
                .iter()
                .map(|it| GainKey::new(it.frame, it.value - own));
            let keys: Vec<GainKey> = keys.collect();
            let keys = match keys.is_empty() {
                true => Json::Null,
                false => keys.to_value(),
            };
            set_item(board, id, one("gainKeys", keys), summary)
        }
        Curve::Speed if knots.is_empty() => set_speed(board, id, clip.item.speed_at(0.0)),
        Curve::Speed => {
            let keys = knots.iter().map(|knot| {
                let mut key = SpeedKey::new(knot.frame, knot.value);
                key.ease = Some(ramp_ease(knot.ease)).filter(|it| *it != RampEase::Linear);
                key
            });
            let keys: Vec<SpeedKey> = keys.collect();
            set_speed_keys(board, id, &keys)
        }
    }
}

fn summary(verb: &str, curve: Curve) -> String {
    format!("{verb} a key for {}", curve.name().to_lowercase())
}

/// Adds a key with the value the item has there.
pub fn add_knot(board: &Board, id: &str, curve: Curve, frame: f64) -> Planned {
    let clip = found(board, id)?;
    let frame = frame_in(clip, frame);
    if curve.knot_at(&clip.item, frame).is_some() {
        return Ok(super::Plan::default());
    }
    let mut knots: Vec<Knot> = curve.knots(&clip.item).collect();
    let before = knots.iter().rfind(|knot| knot.frame < frame);
    let value = curve.now(board, clip, frame);
    knots.push(Knot {
        frame,
        value: match curve {
            Curve::Speed | Curve::Volume => (value * 1000.0).round() / 1000.0,
            Curve::Key(_) => curve.allowed(value),
        },
        ease: before.map_or(KeyEase::Linear, |knot| knot.ease),
    });
    write(board, clip, curve, knots, summary("Add", curve))
}

pub fn remove_knot(board: &Board, id: &str, curve: Curve, frame: f64) -> Planned {
    let clip = found(board, id)?;
    let knots = curve.knots(&clip.item).filter(|knot| knot.frame != frame);
    write(
        board,
        clip,
        curve,
        knots.collect(),
        summary("Remove", curve),
    )
}

/// Takes a key to another frame and value, or a copy of it. A key already there gives way.
pub fn move_knot(
    board: &Board,
    id: &str,
    curve: Curve,
    from: f64,
    (frame, value): (f64, f64),
    copies: bool,
) -> Planned {
    let clip = found(board, id)?;
    let frame = frame_in(clip, frame);
    let Some(moved) = curve.knot_at(&clip.item, from) else {
        return Err("That key isn't there any more.".into());
    };
    let stays = |knot: &Knot| knot.frame != frame && (copies || knot.frame != from);
    let mut knots: Vec<Knot> = curve.knots(&clip.item).filter(stays).collect();
    knots.push(Knot {
        frame,
        value: match value == moved.value {
            true => value,
            false => curve.allowed(value),
        },
        ..moved
    });
    let verb = if copies { "Copy" } else { "Move" };
    write(board, clip, curve, knots, summary(verb, curve))
}

/// How the curve goes on from a key. Properties with a key on the same frame share it.
pub fn ease_knot(board: &Board, id: &str, curve: Curve, frame: f64, ease: KeyEase) -> Planned {
    let clip = found(board, id)?;
    let summary = format!("Easing of {}", curve.name().to_lowercase());
    if let Curve::Key(_) = curve {
        let mut keys = keys_of(&clip.item).to_vec();
        for key in keys.iter_mut().filter(|key| key.frame == frame) {
            key.ease = Some(ease).filter(|ease| *ease != KeyEase::Linear);
        }
        let set = [keys_field(keys)].into_iter().collect();
        return set_item(board, id, set, summary);
    }
    let knots = curve.knots(&clip.item).map(|knot| Knot {
        ease: if knot.frame == frame { ease } else { knot.ease },
        ..knot
    });
    write(board, clip, curve, knots.collect(), summary)
}

#[cfg(test)]
mod tests {
    use super::super::super::board::tests::{one_clip, sample};
    use super::*;

    const OPACITY: Curve = Curve::Key(KeyProperty::Opacity);
    const SCALE: Curve = Curve::Key(KeyProperty::Scale);

    fn first(board: &Board) -> &Clip {
        &board.lanes[board.main().unwrap()].clips[0]
    }

    fn after(board: &Board, plan: Planned) -> Board {
        plan.unwrap().preview(board)
    }

    fn frames(board: &Board, curve: Curve) -> Vec<f64> {
        curve
            .knots(&first(board).item)
            .map(|knot| knot.frame)
            .collect()
    }

    #[test]
    fn a_key_moves_without_those_of_other_properties() {
        let board = sample();
        let id = first(&board).id().to_string();
        let board = after(&board, add_knot(&board, &id, OPACITY, 10.0));
        let board = after(&board, add_knot(&board, &id, SCALE, 10.0));
        let board = after(
            &board,
            move_knot(&board, &id, OPACITY, 10.0, (20.0, 0.5), false),
        );
        assert_eq!(frames(&board, OPACITY), [20.0]);
        assert_eq!(frames(&board, SCALE), [10.0]);
        let board = after(
            &board,
            move_knot(&board, &id, OPACITY, 20.0, (30.0, 0.5), true),
        );
        assert_eq!(frames(&board, OPACITY), [20.0, 30.0]);
        let board = after(&board, remove_knot(&board, &id, OPACITY, 20.0));
        let board = after(&board, remove_knot(&board, &id, OPACITY, 30.0));
        assert_eq!(frames(&board, OPACITY), [0.0; 0]);
        assert_eq!(frames(&board, SCALE), [10.0]);
    }

    #[test]
    fn a_key_keeps_its_easing_when_it_moves() {
        let board = sample();
        let id = first(&board).id().to_string();
        let board = after(&board, add_knot(&board, &id, SCALE, 5.0));
        let board = after(
            &board,
            ease_knot(&board, &id, SCALE, 5.0, KeyEase::SpringSnap),
        );
        let board = after(
            &board,
            move_knot(&board, &id, SCALE, 5.0, (8.0, 2.0), false),
        );
        let knot = SCALE.knot_at(&first(&board).item, 8.0).unwrap();
        assert_eq!((knot.value, knot.ease), (2.0, KeyEase::SpringSnap));
    }

    #[test]
    fn keys_of_the_speed_change_the_length() {
        let board = one_clip();
        let clip = first(&board);
        let id = clip.id().to_string();
        let board = after(&board, add_knot(&board, &id, Curve::Speed, 0.0));
        let one = board.clip(&id).unwrap().duration;
        assert_eq!(one, clip.duration);
        let plan = move_knot(&board, &id, Curve::Speed, 0.0, (0.0, 2.0), false);
        let board = after(&board, plan);
        assert_eq!(board.clip(&id).unwrap().duration, (one / 2.0).round());
    }
}
