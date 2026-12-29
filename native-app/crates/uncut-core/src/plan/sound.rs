use uncut_compat::number::{round, to_fixed, to_text};
use uncut_model::{Edge, Frame, GainKey, Item, JsonField};

use super::desk::Desk;
use super::fields::Fields;
use super::labels::item_name;
use super::{GONE, Plan, Planned};
use crate::sound::{GainCurve, sound_media};

const LOUDEST: f64 = 12.0;
const SILENCE: f64 = -60.0;

const KEY_GONE: &str = "That volume key isn't there any more.";

/// A volume as it's stored: in tenths of a dB within what a slider reaches.
pub(super) fn decibels(db: f64) -> f64 {
    tenths(db.clamp(SILENCE, LOUDEST))
}

fn tenths(value: f64) -> f64 {
    round(value * 10.0) / 10.0
}

/// "−6 dB", "+3.5 dB", "−∞ dB (silent)"
pub(super) fn volume_words(db: f64) -> String {
    if db <= SILENCE {
        return "−∞ dB (silent)".to_owned();
    }
    let db = tenths(db);
    let sign = match db {
        db if db < 0.0 => "−",
        db if db > 0.0 => "+",
        _ => "",
    };
    format!("{sign}{} dB", to_text(db.abs()))
}

fn sorted_keys(item: &Item) -> Vec<GainKey> {
    let mut keys = item.gain_keys.clone().unwrap_or_default();
    keys.sort_by(|one, other| one.frame.total_cmp(&other.frame));
    keys
}

/// The dB of a key that keeps the item's volume with it within what a slider reaches.
fn key_decibels(item: &Item, db: f64) -> f64 {
    let own = item.gain_db.unwrap_or(0.0);
    tenths(db.max(SILENCE - own).min(LOUDEST - own))
}

/// The volume of an item at one of its frames, in dB: what the line on it shows.
pub fn volume_at(item: &Item, local: Frame) -> f64 {
    let local = local.max(0.0).min(item.duration);
    item.gain_db.unwrap_or(0.0) + GainCurve::new(item.gain_keys.as_deref()).at(local)
}

impl Desk {
    fn sounding(&self, item: &str) -> Result<&Item, String> {
        let item = self.find(item).ok_or(GONE)?.item;
        match sound_media(self.project(), item) {
            Some(_) => Ok(item),
            None => Err("That item has no sound.".to_owned()),
        }
    }

    /// One change of an item's fields, when it may be edited.
    pub(super) fn update(&self, item: &str, fields: Fields, summary: String) -> Planned {
        self.editable(item)?;
        Ok(Plan::new(vec![fields.update(item)], summary))
    }

    fn seconds(&self, frames: Frame) -> String {
        format!("{} s", to_fixed(frames / self.fps(), 1))
    }

    /// The volume of an item in dB, from -60 (silence) to 12.
    pub fn set_volume(&self, id: &str, db: f64) -> Planned {
        let item = self.sounding(id)?;
        let volume = decibels(db);
        if volume == item.gain_db.unwrap_or(0.0) {
            return Ok(Plan::default());
        }
        let fields = if volume == 0.0 {
            Fields::new().null("gainDb")
        } else {
            Fields::new().number("gainDb", volume)
        };
        let name = item_name(self.project(), item);
        let summary = format!("Set volume of {name} to {}", volume_words(volume));
        self.update(id, fields, summary)
    }

    /// A fade at one end of an item, at most up to the other one.
    pub fn set_fade(&self, id: &str, edge: Edge, frames: Frame) -> Planned {
        let item = self.sounding(id)?;
        let (key, way, own, other) = match edge {
            Edge::Start => ("fadeIn", "in", item.fade_in, item.fade_out),
            Edge::End => ("fadeOut", "out", item.fade_out, item.fade_in),
        };
        let most = item.duration - other.unwrap_or(0.0);
        let fade = f64::max(0.0, round(frames).min(most));
        if fade == own.unwrap_or(0.0) {
            return Ok(Plan::default());
        }
        let name = item_name(self.project(), item);
        let summary = if fade == 0.0 {
            format!("Remove the fade {way} on {name}")
        } else {
            format!("Fade {way} {name} over {}", self.seconds(fade))
        };
        self.update(id, Fields::new().positive(key, fade), summary)
    }

    /// Adds a volume key at a frame of an item: where its line is, or at the item's volume `db`.
    pub fn add_volume_key(&self, id: &str, local: Frame, db: Option<f64>) -> Planned {
        let item = self.sounding(id)?;
        let own = item.gain_db.unwrap_or(0.0);
        let frame = f64::max(0.0, round(local).min(item.duration));
        let level = match db {
            Some(db) => db - own,
            None => GainCurve::new(item.gain_keys.as_deref()).at(frame),
        };
        let level = key_decibels(item, level);
        let mut keys = sorted_keys(item);
        if keys.iter().any(|key| key.frame == frame && key.db == level) {
            return Ok(Plan::default());
        }
        keys.retain(|key| key.frame != frame);
        keys.push(GainKey::new(frame, level));
        keys.sort_by(|one, other| one.frame.total_cmp(&other.frame));
        let at = self.seconds(frame);
        let level = db.map(|_| format!(" ({})", volume_words(own + level)));
        let summary = format!("Add volume key at {at}{}", level.unwrap_or_default());
        let fields = Fields::new().value("gainKeys", keys.to_value());
        self.update(id, fields, summary)
    }

    /// Moves one of an item's volume keys, counted in time order, to a frame and an item's volume.
    /// It stays a frame clear of the keys beside it.
    pub fn move_volume_key(&self, id: &str, index: usize, local: Frame, db: f64) -> Planned {
        let item = self.find(id).ok_or(GONE)?.item;
        let own = item.gain_db.unwrap_or(0.0);
        let mut keys = sorted_keys(item);
        let key = keys.get(index).ok_or(KEY_GONE)?.clone();
        let before = index.checked_sub(1).map(|before| keys[before].frame + 1.0);
        let earliest = before.unwrap_or(0.0);
        let after = keys.get(index + 1).map(|after| after.frame - 1.0);
        let latest = after.unwrap_or(item.duration);
        let frame = if earliest > latest {
            key.frame
        } else {
            round(local).min(latest).max(earliest)
        };
        let moved = GainKey::new(frame, key_decibels(item, db - own));
        if moved.frame == key.frame && moved.db == key.db {
            return Ok(Plan::default());
        }
        let at = self.seconds(frame);
        let summary = format!("Move volume key to {at}, {}", volume_words(own + moved.db));
        keys[index] = moved;
        let fields = Fields::new().value("gainKeys", keys.to_value());
        self.update(id, fields, summary)
    }

    pub fn remove_volume_key(&self, id: &str, index: usize) -> Planned {
        let item = self.find(id).ok_or(GONE)?.item;
        let mut keys = sorted_keys(item);
        if index >= keys.len() {
            return Err(KEY_GONE.to_owned());
        }
        let key = keys.remove(index);
        let fields = if keys.is_empty() {
            Fields::new().null("gainKeys")
        } else {
            Fields::new().value("gainKeys", keys.to_value())
        };
        let summary = format!("Remove volume key at {}", self.seconds(key.frame));
        self.update(id, fields, summary)
    }
}

/// The height of a volume on the line and the faders, 0 at the top (12 dB) and 1 at the bottom
/// (-60 dB): 0 dB is a quarter down, and the last quarter holds what is under -24 dB.
pub fn level_height(db: f64) -> f64 {
    let db = db.clamp(SILENCE, LOUDEST);
    if db >= -24.0 {
        (12.0 - db) / 36.0 * 0.75
    } else {
        0.75 + (-24.0 - db) / 36.0 * 0.25
    }
}

/// The volume at a height of the line.
pub fn level_at_height(height: f64) -> f64 {
    let height = height.clamp(0.0, 1.0);
    if height <= 0.75 {
        12.0 - height / 0.75 * 36.0
    } else {
        -24.0 - (height - 0.75) / 0.25 * 36.0
    }
}
