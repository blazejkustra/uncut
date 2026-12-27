//! Numbers and objects as the agents get them.

use serde_json::{Map, Value};
use uncut_compat::number::round;

/// An object that is filled field by field.
#[derive(Clone, Debug, Default)]
pub(super) struct Fields(Map<String, Value>);

impl Fields {
    pub fn new() -> Self {
        Self::default()
    }

    /// What is known of every result.
    pub fn done(is_cached: bool) -> Self {
        Self::new().with("state", "done").with("cached", is_cached)
    }

    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        self.0.insert(key.to_owned(), value.into());
        self
    }

    pub fn maybe(self, key: &str, value: Option<impl Into<Value>>) -> Self {
        match value {
            Some(value) => self.with(key, value),
            None => self,
        }
    }

    /// The fields of another object after these.
    pub fn and(mut self, others: impl Into<Value>) -> Self {
        if let Value::Object(others) = others.into() {
            self.0.extend(others);
        }
        self
    }
}

impl From<Fields> for Value {
    fn from(fields: Fields) -> Self {
        Self::Object(fields.0)
    }
}

pub(super) fn to_hundredth(value: f64) -> f64 {
    round(value * 100.0) / 100.0
}

/// How a moment between two frames is rounded.
#[derive(Clone, Copy, Debug)]
pub(super) enum Toward {
    Earlier,
    Later,
    Nearest,
}

/// A stretch of a media in frames of the project, [start, end).
#[derive(Clone, Copy, Debug)]
pub(super) struct Range {
    pub start: f64,
    pub end: f64,
}

/// Turns seconds of a media into frames of the project.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frames {
    pub fps: f64,
    /// Of the media, in frames.
    pub length: Option<f64>,
}

impl Frames {
    /// A stretch keeps to its inside when its start goes to the later frame and its end to the
    /// earlier one.
    pub fn at(&self, seconds: f64, toward: Toward) -> f64 {
        let frame = seconds * self.fps;
        let frame = match toward {
            Toward::Later => (frame - 1e-6).ceil(),
            Toward::Earlier => (frame + 1e-6).floor(),
            Toward::Nearest => round(frame + 1e-6),
        };
        let last = self.length.filter(|length| *length != 0.0);
        frame.min(last.unwrap_or(f64::INFINITY)).max(0.0)
    }

    /// Whether some of these seconds are in the range.
    pub fn overlap(&self, start: f64, end: f64, range: Option<Range>) -> bool {
        range.is_none_or(|range| start * self.fps < range.end && end * self.fps > range.start)
    }

    pub fn is_in(&self, seconds: f64, range: Option<Range>) -> bool {
        let frame = seconds * self.fps;
        range.is_none_or(|range| frame >= range.start && frame < range.end)
    }
}

/// Of a stored result, where the numbers are known to be.
pub(super) fn number_in(value: &Value, key: &str) -> f64 {
    value[key].as_f64().unwrap_or_default()
}

pub(super) fn list_in<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map_or(&[], Vec::as_slice)
}
