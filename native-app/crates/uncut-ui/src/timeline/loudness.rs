//! How loud a clip is over its own frames, as its waveform and its volume line show it.

use uncut_model::Item;

/// The top of a sound lane.
pub const MOST_DB: f64 = 12.0;
const LEAST_DB: f64 = -48.0;
/// 0 dB lies a quarter down from the top.
const ZERO_AT: f64 = 0.25;

/// Volume and keys, in decibels.
pub fn decibels_at(item: &Item, local: f64) -> f64 {
    item.gain_db.unwrap_or(0.0) + keys_at(item, local)
}

fn keys_at(item: &Item, local: f64) -> f64 {
    let keys = item.gain_keys.as_deref().unwrap_or_default();
    let next = keys.iter().position(|key| key.frame > local);
    match next {
        None => keys.last().map_or(0.0, |key| key.db),
        Some(0) => keys[0].db,
        Some(next) => {
            let (from, to) = (&keys[next - 1], &keys[next]);
            let part = (local - from.frame) / (to.frame - from.frame);
            from.db + (to.db - from.db) * part
        }
    }
}

/// The factor on the samples, fades included.
pub fn gain_at(item: &Item, local: f64) -> f64 {
    let ramp = |length: Option<f64>, inside: f64| match length {
        Some(length) if length > 0.0 => (inside / length).clamp(0.0, 1.0),
        _ => 1.0,
    };
    let fades = ramp(item.fade_in, local) * ramp(item.fade_out, item.duration - local);
    10_f64.powf(decibels_at(item, local) / 20.0) * fades
}

/// Where a volume lies in a lane, from 0 at the top to 1.
pub fn level_of(db: f64) -> f64 {
    if db >= 0.0 {
        return ZERO_AT * (1.0 - (db / MOST_DB).min(1.0));
    }
    ZERO_AT + (1.0 - ZERO_AT) * (db / LEAST_DB).min(1.0)
}

/// The volume at a place: the way back of `level_of`, also past the ends.
pub fn decibels_of(level: f64) -> f64 {
    match level <= ZERO_AT {
        true => MOST_DB * (1.0 - level / ZERO_AT),
        false => LEAST_DB * (level - ZERO_AT) / (1.0 - ZERO_AT),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uncut_model::JsonField;

    fn item() -> Item {
        Item::from_value(json!({
            "id": "a", "type": "audio", "media": "m", "start": 0, "duration": 100,
            "gainDb": -6, "fadeIn": 10, "fadeOut": 20,
            "gainKeys": [{ "frame": 40, "db": 0 }, { "frame": 60, "db": -12 }],
        }))
        .unwrap()
    }

    #[test]
    fn keys_ramp_in_decibels_and_hold_at_the_ends() {
        let at = |frame| decibels_at(&item(), frame);
        assert_eq!((at(0.0), at(50.0), at(99.0)), (-6.0, -12.0, -18.0));
    }

    #[test]
    fn fades_reach_silence() {
        assert_eq!(gain_at(&item(), 0.0), 0.0);
        assert_eq!(gain_at(&item(), 100.0), 0.0);
        assert!((gain_at(&item(), 30.0) - 0.501).abs() < 0.001);
    }

    #[test]
    fn the_line_has_its_two_fixed_places() {
        assert_eq!((level_of(12.0), level_of(0.0)), (0.0, 0.25));
        assert_eq!(level_of(-90.0), 1.0);
    }
}
