//! The project's own settings, shown while nothing is selected.

use std::path::Path;

use gpui::{
    AnyElement, App, Context, IntoElement as _, ParentElement as _, SharedString, Styled as _,
    Window, div, px,
};
use serde_json::Value as Json;
use uncut_model::{JsonField as _, Project};
use uncut_protocol::CopyFor;

use super::Inspector;
use super::motion_blur;
use super::rows::{fact, kept, note, row};
use super::section::Section;
use super::typed::Target;
use super::vision;
use crate::assets::Icon;
use crate::away;
use crate::desk::Models;
use crate::number;
use crate::parts::{Button, ColourField, NumberField, Select, Switch};
use crate::shell::new_project::{PRESETS, RATES};
use crate::shell::welcome::short_path;
use crate::timeline::board::Board;
use crate::timeline::plan::{
    FORMATS, Keeps, SIDES, TARGETS, one, resize_canvas, set_project, set_target, target_of,
};
use crate::values::{Keep, apply, change, named, offered};

const RATE_STAYS: &str = "The frame rate can only change while the timeline is empty.";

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

fn is_empty(board: &Board) -> bool {
    board.lanes.iter().all(|lane| lane.track.items.is_empty())
}

fn size(models: &Models, board: &Board, keeps: Keeps) -> AnyElement {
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
            let planned = |board: &Board, _: f64| Ok(resize_canvas(board, (width, height), keeps));
            apply(&models, Keep::Edit, planned, window, cx);
        }
    });
    row("Canvas", select.otherwise(own))
}

fn sides(models: &Models, board: &Board, keeps: Keeps) -> AnyElement {
    let canvas = &board.project.canvas;
    let (width, height) = (canvas.width, canvas.height);
    let field = |name: &'static str, short: &'static str, now: f64, is_width: bool| {
        let models = models.clone();
        let change = move |to, window: &mut Window, cx: &mut App| {
            let planned = |board: &Board, now: f64, _: f64| {
                let canvas = &board.project.canvas;
                let size = match is_width {
                    true => (now, canvas.height),
                    false => (canvas.width, now),
                };
                Ok(resize_canvas(board, size, keeps))
            };
            change(&models, to, planned, window, cx);
        };
        NumberField::new(name, name, now, now.to_string(), change)
            .label(short)
            .label_inside()
            .filling()
            .step(2.0)
            .range(SIDES.0, SIDES.1)
    };
    div()
        .flex()
        .gap(px(8.0))
        .py(px(2.0))
        .child(field("Canvas width", "W", width, true))
        .child(field("Canvas height", "H", height, false))
        .into_any_element()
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
    let reason = (!is_empty(board)).then_some(RATE_STAYS);
    let select = select.otherwise(format!("{now} fps")).disabled(reason);
    row("Frame rate", select)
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
    let target = target_of(&board.project);
    let chosen = TARGETS.iter().position(|(lufs, _)| *lufs == target);
    let names = TARGETS.map(|(lufs, name)| format!("{name}, {}", number::lufs(lufs)));
    let models = models.clone();
    let select = Select::new("Loudness", "Loudness", names, chosen, {
        move |index, window, cx| {
            let planned = |board: &Board, _: f64| Ok(set_target(&board.project, TARGETS[index].0));
            apply(&models, Keep::Edit, planned, window, cx);
        }
    });
    row("Loudness", select.otherwise(number::lufs(target)))
}

fn folder(models: &Models, cx: &App) -> Option<AnyElement> {
    let dir = models.session.read(cx).open()?.snapshot.dir.clone();
    let shown = short_path(&dir, None);
    let button = Button::quiet("project-folder", "Show in Finder")
        .with_icon(Icon::FolderOpen)
        .on_press(move |_, window, cx| away::reveal(Path::new(&dir), window, cx));
    let rows = div()
        .flex()
        .flex_col()
        .items_start()
        .child(note(shown))
        .child(div().ml(px(-8.0)).child(button));
    Some(rows.into_any_element())
}

fn other_formats(board: &Board) -> impl Iterator<Item = &'static (&'static str, f64, f64)> {
    let canvas = &board.project.canvas;
    let (across, down) = (canvas.width, canvas.height);
    let formats = FORMATS.iter();
    formats.filter(move |(_, width, height)| width * down != height * across)
}

fn formats(models: &Models, board: &Board, keeps: Keeps) -> Vec<AnyElement> {
    let buttons = other_formats(board).map(|&(name, width, height)| {
        let models = models.clone();
        Button::secondary(name, name)
            .named(format!("New format {name}"))
            .on_press(move |_, window, cx| {
                let shape = CopyFor {
                    format: name.to_string(),
                    width,
                    height,
                };
                models.session.update(cx, |session, cx| {
                    session.copy_for(shape, keeps, window, cx);
                });
            })
    });
    let buttons = div()
        .flex()
        .flex_wrap()
        .gap(px(6.0))
        .py(px(4.0))
        .children(buttons);
    let about = note("Opens a copy next to this project, with a new conversation.");
    vec![buttons.into_any_element(), about]
}

impl Inspector {
    fn places_switch(&self, cx: &mut Context<Self>) -> AnyElement {
        let is_on = self.keeps.places;
        let flip = cx.listener(|this, is_on: &bool, _, cx| {
            this.keeps.places = *is_on;
            cx.notify();
        });
        let name = "Keep positions";
        let switch = Switch::new(name, name, is_on, move |on, window, cx| {
            flip(&on, window, cx)
        });
        row(name, switch)
    }

    fn people_switch(&self, board: &Board, cx: &mut Context<Self>) -> AnyElement {
        let project = &board.project;
        let is_on = other_formats(board).any(|(_, w, h)| self.keeps.people_in(project, (*w, *h)));
        let flip = cx.listener(|this, is_on: &bool, _, cx| {
            this.keeps.people = Some(*is_on);
            cx.notify();
        });
        let name = "Keep people in the picture";
        let switch = Switch::new(name, name, is_on, move |on, window, cx| {
            flip(&on, window, cx)
        });
        let reason = "Every item keeps its position now. Turn that off first.";
        let reason: Option<SharedString> = self.keeps.places.then(|| reason.into());
        row(name, switch.disabled(reason))
    }

    pub fn project_sections(
        &mut self,
        board: &Board,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Section> {
        let models = self.models.clone();
        let has_items = !is_empty(board);
        let keeps = Keeps {
            places: has_items && self.keeps.places,
            ..self.keeps
        };
        let name = &board.project.name;
        let name = self.typed(Target::Name, "Project name".into(), name, window, cx);
        let length = fact("Length", number::clock(board.end / board.fps));
        let project = [Some(name), Some(length), folder(&models, cx)];
        let canvas = [
            Some(size(&models, board, keeps)),
            Some(sides(&models, board, keeps)),
            has_items.then(|| self.places_switch(cx)),
            Some(rate(&models, board)),
            Some(background(&models, board)),
        ];
        let mut output = vec![loudness(&models, board)];
        output.extend(motion_blur::of_project(&models, board));
        let mut sections = vec![
            Section::new("Project", project.into_iter().flatten().collect()),
            Section::new("Canvas", canvas.into_iter().flatten().collect()),
        ];
        if has_items {
            let mut rows = vision::film_rows(&models, cx);
            rows.push(self.people_switch(board, cx));
            rows.extend(formats(&models, board, keeps));
            sections.push(Section::new("New format", rows));
        }
        sections.push(Section::new("Sound and motion", output));
        sections
    }
}
