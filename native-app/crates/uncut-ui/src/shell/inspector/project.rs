//! The project's own settings, shown while nothing is selected.

use gpui::{AnyElement, SharedString};
use serde_json::{Value as Json, json};
use uncut_model::{JsonField, Object, Project};

use super::rows::{fact, kept, row};
use super::section::Section;
use crate::desk::Models;
use crate::number;
use crate::parts::{ColourField, Select, Switch};
use crate::shell::new_project::{PRESETS, RATES};
use crate::timeline::board::Board;
use crate::timeline::plan::{one, set_project};
use crate::values::{Keep, apply, named, offered};

const LOUDNESS: [(f64, &str); 4] = [
    (-14.0, "Normal, \u{2212}14 LUFS"),
    (-16.0, "Quieter, \u{2212}16 LUFS"),
    (-23.0, "Broadcast, \u{2212}23 LUFS"),
    (-27.0, "Cinema, \u{2212}27 LUFS"),
];

/// The shapes of a new project without those that differ only in their frame rate.
fn sizes() -> Vec<(&'static str, f64, f64)> {
    let mut sizes: Vec<(&'static str, f64, f64)> = Vec::new();
    for preset in &PRESETS {
        let known = |it: &(&str, f64, f64)| (it.1, it.2) == (preset.width, preset.height);
        if !sizes.iter().any(known) {
            sizes.push((preset.name, preset.width, preset.height));
        }
    }
    sizes
}

fn fields(value: Option<&impl JsonField>) -> Object {
    match value.map(JsonField::to_value) {
        Some(Json::Object(fields)) => fields,
        _ => Object::new(),
    }
}

fn edit(
    models: &Models,
    keep: Keep,
    set: impl FnOnce(&Project) -> (&'static str, Json),
    summary: &'static str,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
) {
    let planned = |board: &Board, _| {
        let (key, value) = set(&board.project);
        Ok(set_project(&board.project, one(key, value), summary))
    };
    apply(models, keep, planned, window, cx);
}

fn canvas_with(
    project: &Project,
    change: impl FnOnce(&mut uncut_model::Canvas),
) -> (&'static str, Json) {
    let mut canvas = project.canvas.clone();
    change(&mut canvas);
    ("canvas", canvas.to_value())
}

fn size(models: &Models, board: &Board) -> AnyElement {
    let canvas = &board.project.canvas;
    let sizes = sizes();
    let names = sizes
        .iter()
        .map(|(name, width, height)| format!("{name}, {width} × {height}"));
    let chosen = sizes
        .iter()
        .position(|(_, width, height)| (*width, *height) == (canvas.width, canvas.height));
    let models = models.clone();
    let own = format!("{} × {}", canvas.width, canvas.height);
    let select = Select::new("Canvas", "Canvas", names.collect::<Vec<_>>(), chosen, {
        move |index, window, cx| {
            let (_, width, height) = self::sizes()[index];
            let set = |project: &Project| {
                canvas_with(project, |it| (it.width, it.height) = (width, height))
            };
            edit(&models, Keep::Edit, set, "Size of the canvas", window, cx);
        }
    });
    row("Canvas", select.otherwise(own))
}

fn rate(models: &Models, board: &Board) -> AnyElement {
    let now = board.project.canvas.fps;
    let models = models.clone();
    let select = Select::new(
        "Frame rate",
        "Frame rate",
        RATES.map(|rate| format!("{rate} fps")),
        RATES.iter().position(|rate| *rate == now),
        move |index, window, cx| {
            let set = |project: &Project| canvas_with(project, |it| it.fps = RATES[index]);
            edit(&models, Keep::Edit, set, "Frame rate", window, cx);
        },
    );
    row("Frame rate", select.otherwise(format!("{now} fps")))
}

fn background(models: &Models, board: &Board) -> AnyElement {
    let project = &board.project;
    let now = project.canvas.background.as_deref().unwrap_or("#000000");
    let models = models.clone();
    let field = ColourField::new(
        "Background",
        "Background",
        named(project, now),
        offered(project),
        move |paint, window, cx| {
            let (keep, colour) = kept(&paint);
            let set = |project: &Project| {
                canvas_with(project, |it| it.background = Some(colour.to_string()))
            };
            edit(&models, keep, set, "Background", window, cx);
        },
    );
    row("Background", field)
}

fn loudness(models: &Models, board: &Board) -> AnyElement {
    let master = board.project.master.as_ref();
    let target = master.and_then(|it| Some(it.loudness.as_ref()?.target_lufs));
    let chosen = match target {
        None => Some(0),
        Some(target) => LOUDNESS
            .iter()
            .position(|(it, _)| *it == target)
            .map(|it| it + 1),
    };
    let names = std::iter::once("As mixed").chain(LOUDNESS.iter().map(|(_, name)| *name));
    let models = models.clone();
    let select = Select::new("Loudness", "Loudness", names, chosen, {
        move |index, window, cx| {
            let set = |project: &Project| {
                let mut master = fields(project.master.as_ref());
                match index.checked_sub(1) {
                    None => drop(master.shift_remove("loudness")),
                    Some(index) => {
                        let target = json!({ "targetLufs": LOUDNESS[index].0.to_value() });
                        master.insert("loudness".to_string(), target);
                    }
                }
                ("master", Json::Object(master))
            };
            edit(&models, Keep::Edit, set, "Loudness target", window, cx);
        }
    });
    let own = target.map_or_else(SharedString::default, |it| {
        number::with_unit(it, 1.0, "LUFS").into()
    });
    row("Loudness", select.otherwise(own))
}

fn motion_blur(models: &Models, board: &Board) -> AnyElement {
    let blur = board.project.motion_blur.as_ref();
    let is_on = blur.is_some_and(|it| it.on == Some(true));
    let models = models.clone();
    let switch = Switch::new("Motion blur", "Motion blur", is_on, move |_, window, cx| {
        let set = |project: &Project| {
            let mut blur = fields(project.motion_blur.as_ref());
            blur.insert("on".to_string(), Json::Bool(!is_on));
            ("motionBlur", Json::Object(blur))
        };
        edit(&models, Keep::Edit, set, "Motion blur", window, cx);
    });
    row("Motion blur", switch)
}

pub fn section(models: &Models, board: &Board) -> Section {
    let rows = vec![
        size(models, board),
        rate(models, board),
        background(models, board),
        loudness(models, board),
        motion_blur(models, board),
        fact("Length", number::clock(board.end / board.fps)),
    ];
    Section::new("Project", rows)
}
