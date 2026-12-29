use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use uncut_core::plan::{BeatMap, Beats, Desk, MediaPart, Snap};
use uncut_model::{Edge, Frame, Id, JsonField, Modules, Project};

/// What a case asks, on the project it asks it about.
pub struct Gesture<'a> {
    pub modules: &'a Arc<Modules>,
    pub desk: Desk,
    pub input: &'a Value,
}

/// How the window snaps while something is dragged.
pub struct Snapping {
    pub playhead: Frame,
    pub threshold: Frame,
    pub pixels_per_frame: f64,
    pub beats: Option<BeatMap>,
}

impl Snapping {
    pub fn beats(&self) -> Option<Beats<'_>> {
        self.beats.as_ref().map(|by_media| Beats {
            by_media,
            pixels_per_frame: self.pixels_per_frame,
        })
    }
}

pub fn text<'a>(object: &'a Value, key: &str) -> Result<&'a str> {
    let text = object[key].as_str();
    text.with_context(|| format!("{key} is a text"))
}

pub fn number(object: &Value, key: &str) -> Result<f64> {
    let number = object[key].as_f64();
    number.with_context(|| format!("{key} is a number"))
}

pub fn numbers(object: &Value, key: &str) -> Result<Vec<f64>> {
    let list = object[key].as_array();
    let list = list.with_context(|| format!("{key} is a list"))?;
    let numbers = list.iter().map(Value::as_f64).collect::<Option<_>>();
    numbers.with_context(|| format!("{key} holds numbers"))
}

pub fn ids(object: &Value, key: &str) -> Result<Vec<Id>> {
    read(&object[key]).with_context(|| format!("{key} holds ids"))
}

/// A value the model knows how to read, such as an edge or an op.
pub fn read<T: JsonField>(value: &Value) -> Result<T> {
    let read = T::from_value(value.clone());
    read.map_err(|error| anyhow::anyhow!("{value}: {error:?}"))
}

impl<'a> Gesture<'a> {
    pub fn new(modules: &'a Arc<Modules>, input: &'a Value, project: &Value) -> Result<Self> {
        let empty = json!({ "format": "uncut/0", "name": "", "media": [], "tracks": [],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 } });
        let project = if project.is_null() { &empty } else { project };
        Ok(Self {
            modules,
            desk: Desk::new(Arc::new(read::<Project>(project)?)),
            input,
        })
    }

    pub fn text(&self, key: &str) -> Result<&'a str> {
        text(self.input, key)
    }

    pub fn some_text(&self, key: &str) -> Option<&'a str> {
        self.input[key].as_str()
    }

    pub fn item(&self) -> Result<&'a str> {
        self.text("item")
    }

    pub fn number(&self, key: &str) -> Result<f64> {
        number(self.input, key)
    }

    pub fn some_number(&self, key: &str) -> Option<f64> {
        self.input[key].as_f64()
    }

    pub fn index(&self, key: &str) -> Result<usize> {
        let index = self.input[key].as_u64();
        Ok(index.with_context(|| format!("{key} is an index"))? as usize)
    }

    pub fn is(&self, key: &str) -> bool {
        self.input[key] == true
    }

    pub fn ids(&self, key: &str) -> Result<Vec<Id>> {
        ids(self.input, key)
    }

    pub fn read<T: JsonField>(&self, key: &str) -> Result<T> {
        read(&self.input[key])
    }

    /// What an action of the window is called with.
    pub fn argument(&self, index: usize) -> Result<&'a str> {
        let argument = self.input["with"][index].as_str();
        argument.with_context(|| format!("argument {index} is a text"))
    }

    pub fn part(&self) -> Result<Option<MediaPart>> {
        let Some(part) = self.input.get("part") else {
            return Ok(None);
        };
        Ok(Some(MediaPart {
            from: number(part, "in")?,
            frames: number(part, "frames")?,
        }))
    }

    pub fn snapping(&self) -> Result<Option<Snapping>> {
        let Some(snap) = self.input.get("snap") else {
            return Ok(None);
        };
        let beats = snap.get("beats").and_then(Value::as_object);
        let beats = beats.map(|beats| {
            let read = |(media, seconds): (&String, &Value)| {
                Ok((media.clone(), read::<Vec<f64>>(seconds)?))
            };
            beats.iter().map(read).collect::<Result<BeatMap>>()
        });
        Ok(Some(Snapping {
            playhead: number(snap, "playhead")?,
            threshold: number(snap, "threshold")?,
            pixels_per_frame: number(snap, "pixelsPerFrame")?,
            beats: beats.transpose()?,
        }))
    }

    /// What the moving items stick to.
    pub fn snap(&self, moving: &[&str]) -> Result<Option<Snap>> {
        let moving: HashSet<Id> = moving.iter().map(|id| (*id).to_owned()).collect();
        self.snap_to(|snapping| {
            let beats = snapping.beats();
            self.desk
                .snap_targets(snapping.playhead, &moving, beats.as_ref())
        })
    }

    /// What the edge of the input's item sticks to.
    pub fn trim_snap(&self) -> Result<Option<Snap>> {
        let (item, edge) = (self.item()?, self.read::<Edge>("edge")?);
        self.snap_to(|snapping| {
            let beats = snapping.beats();
            self.desk
                .trim_snap_targets(snapping.playhead, item, edge, beats.as_ref())
        })
    }

    fn snap_to(&self, targets: impl Fn(&Snapping) -> Vec<Frame>) -> Result<Option<Snap>> {
        let snapping = self.snapping()?;
        Ok(snapping.map(|snapping| Snap {
            targets: targets(&snapping),
            threshold: snapping.threshold,
        }))
    }
}
