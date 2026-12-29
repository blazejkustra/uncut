//! `format_change`: the film in another shape, as the user's New format makes it.

use std::iter;

use serde_json::{Value, json};
use uncut_core::clip_box::Size;
use uncut_core::plan::{FORMATS, NewSize, Plan, SIDES};
use uncut_model::{Id, Op, Project};
use uncut_protocol::agent::TurnEdit;
use uncut_store::EditingSession;

use super::arguments::{check_flag, is_on, text};
use super::made::{Edited, Editor};
use super::{Arguments, Call, ToolAnswer, people};
use crate::hosts::Formats;

const MISSING: &str = "Uncut can't change the format of a film here.";
const WHERE: &str =
    "where must be \"here\" (this project) or \"copy\" (another version beside it).";
const REFUSED: &str = "The film keeps its shape. If something in it is locked, ask the user to unlock it, or make the version as a copy (where: \"copy\").";
const FITTED: &str = "Everything is placed for the new shape already: look at it with render_frames or contact_sheet, and change only what looks wrong.";
const STAYED: &str = "Only the canvas changed: every item is where it was.";

struct Wish {
    /// "9:16", or "1440x1080" for a size of its own.
    label: String,
    size: NewSize,
    keeps_people: bool,
}

pub async fn change(call: Call) -> ToolAnswer {
    let Some(formats) = call.caller.hosts().formats.clone() else {
        return ToolAnswer::refused(MISSING);
    };
    let wish = match read(&call.arguments, &call.view.project) {
        Ok(wish) => wish,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    match text(&call.arguments, "where") {
        Some("here") => {
            let keeps_people = wish.keeps_people;
            let make = move |session: &mut EditingSession, by: &Editor| {
                make_on(session, by, formats.as_ref(), &wish)
            };
            let answer = call.caller.edit(Box::new(make)).await;
            if answer.is_error || !keeps_people {
                return answer;
            }
            let before = Size::of_canvas(&call.view.project.canvas);
            answer.with_fields(&people::keep(&call.caller, before).await)
        }
        Some("copy") => copy(&call, formats.as_ref(), wish).await,
        _ => ToolAnswer::refused(WHERE),
    }
}

/// The shape that a call asks for, as the user reads it.
pub(crate) fn label_of(arguments: &Arguments) -> Option<String> {
    if let Some(format) = text(arguments, "format") {
        return Some(format.to_string());
    }
    let side = |name: &str| arguments.get(name)?.as_f64();
    Some(format!("{}x{}", side("width")?, side("height")?))
}

fn read(arguments: &Arguments, project: &Project) -> Result<Wish, String> {
    let now = &project.canvas;
    check_flag(arguments, "keepPlaces")?;
    let (width, height) = sides(arguments)?;
    if (width, height) == (now.width, now.height) {
        return Err(format!("The film is {width} × {height} already."));
    }
    Ok(Wish {
        label: label_of(arguments).unwrap_or_default(),
        size: NewSize {
            width,
            height,
            keeps_places: is_on(arguments, "keepPlaces"),
        },
        keeps_people: people::is_wanted(arguments, project, (width, height))?,
    })
}

fn sides(arguments: &Arguments) -> Result<(f64, f64), String> {
    if let Some(format) = arguments.get("format") {
        let known = FORMATS.iter().find(|(name, ..)| *format == *name);
        let known = known.map(|(_, width, height)| (*width, *height));
        return known.ok_or_else(|| {
            let names = FORMATS.map(|(name, ..)| name).join(", ");
            format!("format must be one of {names}; for another size give width and height.")
        });
    }
    let side = |name: &str| {
        let side = arguments.get(name)?.as_f64()?;
        let is_fine = side % 2.0 == 0.0 && (SIDES.0..=SIDES.1).contains(&side);
        is_fine.then_some(side)
    };
    side("width").zip(side("height")).ok_or_else(|| {
        format!(
            "Give a format (\"9:16\"), or width and height as even numbers of pixels from {} to {}.",
            SIDES.0, SIDES.1
        )
    })
}

fn make_on(
    session: &mut EditingSession,
    by: &Editor,
    formats: &dyn Formats,
    wish: &Wish,
) -> Edited {
    let Plan { ops, summary } = formats.resized(session.project(), wish.size);
    let after = match by.make(session, &ops, &summary) {
        Ok(after) => after,
        Err(error) => return by.refusal(session, &error, REFUSED),
    };
    let fitted = items_in(&ops);
    let places = match wish.size.keeps_places {
        true => STAYED,
        false => FITTED,
    };
    let mut answer = json!({
        "canvas": size_of(&after.project),
        "itemsFitted": fitted,
        "revision": after.revision,
        "note": format!("One edit on your turn (Undo turn reverts it). {places}"),
    });
    let others = by.others(session);
    others.add_to(&mut answer);
    let canvas = &after.project.canvas;
    let plural = if fitted == 1 { "" } else { "s" };
    let mut line = format!("Made the canvas {} × {}", canvas.width, canvas.height);
    if fitted > 0 {
        line += &format!(" and fitted {fitted} item{plural} to it");
    }
    Edited {
        answer: ToolAnswer::value(&answer),
        given: others.given,
        edit: Some(TurnEdit {
            revision: after.revision,
            summary,
            lines: vec![line],
            at: None,
            media: None,
        }),
        added_tracks: Vec::new(),
    }
}

/// How many items change, with those inside of nested sequences.
fn items_in(ops: &[Op]) -> usize {
    let mut items: Vec<_> = changed_in(ops).collect();
    items.sort();
    items.dedup();
    items.len()
}

fn changed_in(ops: &[Op]) -> Box<dyn Iterator<Item = &Id> + '_> {
    let changed = ops.iter().flat_map(|op| match op {
        Op::EditSequence(op) => changed_in(&op.ops),
        Op::UpdateItem(op) => Box::new(iter::once(&op.item)),
        _ => Box::new(iter::empty()),
    });
    Box::new(changed)
}

fn size_of(project: &Project) -> Value {
    json!({ "width": project.canvas.width, "height": project.canvas.height })
}

async fn copy(call: &Call, formats: &dyn Formats, wish: Wish) -> ToolAnswer {
    let made = formats.copy(call.view.opening, wish.label, wish.size).await;
    let folder = match made {
        Ok(folder) => folder,
        Err(refusal) => return ToolAnswer::refused(refusal.message),
    };
    call.caller.made_copy(folder.clone()).await;
    let people = match call.caller.on_copy(folder.clone()).await {
        Some(caller) if wish.keeps_people => {
            people::keep(&caller, Size::of_canvas(&call.view.project.canvas)).await
        }
        _ => json!({}),
    };
    let name = folder.file_stem().unwrap_or_default().to_string_lossy();
    ToolAnswer::value(&json!({
        "copy": name,
        "folder": folder.display().to_string(),
        "canvas": { "width": wish.size.width, "height": wish.size.height },
        "note": format!("The copy lies beside the open project, which is unchanged. It is yours to finish now: give project: \"{name}\" to every tool that reads, looks at, changes, checks or reviews it. Look at the whole copy first (contact_sheet, then render_frames), and mend in the copy what doesn't fit its shape. Never change the open project for it."),
    }))
    .with_fields(&people)
}

/// `copy_remove`.
pub async fn remove(call: Call) -> ToolAnswer {
    match call.caller.remove_copy().await {
        Ok(name) => ToolAnswer::value(&json!({ "removed": name })),
        Err(why) => ToolAnswer::refused(why),
    }
}
