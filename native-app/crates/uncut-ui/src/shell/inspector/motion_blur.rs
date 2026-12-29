//! How much graphics blur when they move fast: for the whole project, and off for one of them.

use gpui::{AnyElement, App, Window};
use serde_json::Value as Json;
use uncut_model::{ItemType, JsonField, Object, Project};

use super::rows::{Items, row};
use super::section::Section;
use crate::desk::Models;
use crate::parts::{NumberField, Switch};
use crate::timeline::board::{Board, Clip};
use crate::timeline::plan::{Planned, one, set_item, set_project};
use crate::values::{Keep, apply, change};

const SAMPLES: (f64, f64, f64) = (2.0, 16.0, 4.0);
const SHUTTER: (f64, f64, f64) = (1.0, 360.0, 90.0);

fn with(project: &Project, key: &str, value: Json) -> Planned {
    let now = project.motion_blur.as_ref().map(JsonField::to_value);
    let mut blur = match now {
        Some(Json::Object(blur)) => blur,
        _ => Object::new(),
    };
    blur.insert(key.to_string(), value);
    let set = one("motionBlur", Json::Object(blur));
    Ok(set_project(project, set, "Motion blur"))
}

pub fn of_project(models: &Models, board: &Board) -> Vec<AnyElement> {
    let blur = board.project.motion_blur.as_ref();
    let is_on = blur.and_then(|it| it.on) != Some(false);
    let switched = models.clone();
    let switch = Switch::new("Motion blur", "Motion blur", is_on, move |_, window, cx| {
        let planned = |board: &Board, _: f64| with(&board.project, "on", Json::Bool(!is_on));
        apply(&switched, Keep::Edit, planned, window, cx);
    });
    let mut rows = vec![row("Motion blur", switch)];
    if is_on {
        let samples = blur.and_then(|it| it.samples);
        let shutter = blur.and_then(|it| it.shutter);
        rows.push(number(
            models,
            "Blur samples",
            "samples",
            samples,
            SAMPLES,
            "",
        ));
        rows.push(number(models, "Shutter", "shutter", shutter, SHUTTER, "°"));
    }
    rows
}

fn number(
    models: &Models,
    name: &'static str,
    key: &'static str,
    now: Option<f64>,
    (least, most, usual): (f64, f64, f64),
    unit: &str,
) -> AnyElement {
    let now = now.unwrap_or(usual);
    let models = models.clone();
    let field = NumberField::new(name, name, now, format!("{now}{unit}"), {
        move |to, window: &mut Window, cx: &mut App| {
            let planned = |board: &Board, now: f64, _: f64| {
                with(&board.project, key, Json::from(now.round()))
            };
            change(&models, to, planned, window, cx);
        }
    });
    let field = field.range(least, most).step(1.0).default_value(usual);
    row(name, field.without_label())
}

impl Items<'_> {
    pub fn motion_blur(&self) -> Option<Section> {
        let blur = self.board.project.motion_blur.as_ref();
        let is_on = blur.and_then(|it| it.on) != Some(false);
        let is_graphic = self.item().item_type == ItemType::Graphic;
        let switch = |board: &Board, id: &str, to: bool| {
            let to = if to { Json::Null } else { Json::Bool(false) };
            set_item(board, id, one("motionBlur", to), "Motion blur")
        };
        (is_on && is_graphic).then(|| {
            let reads = |clip: &Clip| clip.item.motion_blur != Some(false);
            Section::new("Motion", vec![self.switch("Motion blur", reads, switch)])
        })
    }
}
