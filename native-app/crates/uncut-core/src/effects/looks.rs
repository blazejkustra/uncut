use std::sync::{Arc, LazyLock};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::Value;
use uncut_compat::json;
use uncut_model::{Project, ProjectLut};

use super::colour::{Adjust, ColourTable, Curve, Rgb};
use crate::params::{Params, clamped};

const MIXER_WEIGHTS: usize = 9;

/// A colour look: a table, or steps that apply in the order of the fields.
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    Table(Arc<ColourTable>),
    Steps(Box<LookSteps>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LookSteps {
    /// Rows for red, green and blue, each a weight for red, green and blue.
    pub(super) mixer: Option<[Rgb; 3]>,
    /// The share of grey mixed in.
    pub(super) mono: f64,
    pub(super) adjust: Option<Adjust>,
    pub(super) curve: Option<Curve>,
    pub(super) channel_curves: [Option<Curve>; 3],
    pub(super) shadows: Option<Tint>,
    pub(super) highlights: Option<Tint>,
    /// How far black is lifted.
    pub(super) fade: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Tint {
    pub colour: Rgb,
    pub amount: f64,
}

/// A look the app comes with.
pub struct BuiltInLook {
    pub id: String,
    pub name: String,
    pub description: String,
    pub look: Look,
}

/// In the order of the panel.
pub static BUILT_IN_LOOKS: LazyLock<Vec<BuiltInLook>> = LazyLock::new(|| {
    let looks = json::parse(include_str!("looks.json")).expect("the app's own looks are JSON");
    let text = |look: &Value, key: &str| look[key].as_str().unwrap_or_default().to_owned();
    let looks = looks
        .as_array()
        .into_iter()
        .flatten()
        .map(|look| BuiltInLook {
            id: text(look, "id"),
            name: text(look, "name"),
            description: text(look, "description"),
            look: Look::in_manifest(&look["look"]),
        });
    looks.collect()
});

/// The look an effect names: the one it carries, one of the project's tables or a built-in one.
pub(super) fn look_of(params: Params, project: &Project) -> Option<Look> {
    let custom = params.get("custom");
    if let Some(custom) = custom.filter(|look| look.is_object() || look.is_array()) {
        return Some(Look::in_manifest(custom));
    }
    let id = params.text("look")?;
    let table = project.luts.iter().flatten().find(|table| table.id == id);
    if let Some(table) = table {
        return Some(Look::Table(Arc::new(ColourTable::of_project(table))));
    }
    let look = BUILT_IN_LOOKS.iter().find(|look| look.id == id)?;
    Some(look.look.clone())
}

impl ColourTable {
    /// Black where the stored table is too short.
    fn of_project(table: &ProjectLut) -> Self {
        let size = table.size as usize;
        let bytes = BASE64_STANDARD.decode(&table.data).unwrap_or_default();
        let (words, _) = bytes.as_chunks::<2>();
        let values: Vec<_> = words
            .iter()
            .map(|word| (f64::from(u16::from_le_bytes(*word)) / f64::from(u16::MAX)) as f32)
            .collect();
        let (colours, _) = values.as_chunks::<3>();
        let mut rgb = colours.to_vec();
        rgb.resize(size.pow(3), [0.0; 3]);
        Self { size, rgb }
    }
}

impl Look {
    /// Reads the look of a manifest. What is no use in it is left out.
    pub fn in_manifest(look: &Value) -> Self {
        let share = |key: &str, most: f64| clamped(look.get(key), 0.0..=most, 0.0);
        let curve = |key: &str| Curve::through(&points_in(&look[key]));
        Self::Steps(Box::new(LookSteps {
            mixer: mixer_in(&look["mixer"]),
            mono: share("mono", 1.0),
            adjust: look
                .get("adjust")
                .map(|adjust| Adjust::new(Params::new(adjust.as_object()))),
            curve: curve("curve"),
            channel_curves: ["red", "green", "blue"].map(curve),
            shadows: Tint::in_value(&look["shadowTint"]),
            highlights: Tint::in_value(&look["highlightTint"]),
            fade: share("fade", 0.5),
        }))
    }
}

impl Tint {
    fn in_value(value: &Value) -> Option<Self> {
        let colour = value["color"].as_array()?;
        let [r, g, b] = colour.as_slice() else {
            return None;
        };
        Some(Self {
            colour: [r, g, b].map(|channel| clamped(Some(channel), 0.0..=1.0, 0.0)),
            amount: clamped(value.get("amount"), 0.0..=1.0, 0.0),
        })
    }
}

fn mixer_in(value: &Value) -> Option<[Rgb; 3]> {
    let weights: Option<Vec<_>> = value.as_array()?.iter().map(Value::as_f64).collect();
    let weights = weights.filter(|weights| weights.len() == MIXER_WEIGHTS)?;
    let (rows, _) = weights.as_chunks::<3>();
    rows.try_into().ok()
}

fn points_in(value: &Value) -> Vec<(f64, f64)> {
    let points = value.as_array().into_iter().flatten();
    points
        .filter_map(|point| Some((point[0].as_f64()?, point[1].as_f64()?)))
        .collect()
}
