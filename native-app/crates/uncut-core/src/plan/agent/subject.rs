use std::sync::Arc;

use serde_json::{Value, json};
use uncut_model::{Id, Item, ItemType, JsonField, MediaKind, ModuleUse, Project, TrackKind};

use super::placement::fresh_id;
use super::{at_op, check_fields, project_after};
use crate::arrange::taken_ids;
use crate::plan::desk::{Desk, Spot};

const NAME: &str = "text_behind_subject";
const CUTOUT: &str = "effect.cutout";

/// The ops that need the picture of a clip looked at first, which this build can't do yet.
const LOOKING: [(&str, &str); 2] = [
    ("reframe", "find the faces in a clip"),
    ("track", "follow an object through a clip"),
];

/// Plain ops for each `text_behind_subject`, planned on the project as the ops before it leave it.
/// `prepare` writes the others out first.
pub fn expand_subjects(
    project: &Arc<Project>,
    ops: &[Value],
    prepare: impl Fn(&[Value]) -> Result<Vec<Value>, String>,
) -> Result<Vec<Value>, String> {
    let mut expanded = Vec::with_capacity(ops.len());
    for (index, raw) in ops.iter().enumerate() {
        let name = raw.get("op").and_then(Value::as_str).unwrap_or_default();
        if let Some((name, what)) = LOOKING.iter().find(|(looking, _)| *looking == name) {
            let why = format!("this build of Uncut can't {what} yet.");
            return Err(at_op(index, name, why));
        }
        let op = raw.as_object().filter(|_| name == NAME);
        let Some(op) = op else {
            expanded.push(raw.clone());
            continue;
        };
        let plan = || {
            check_fields(op, &["op", "texts"])?;
            let before = prepare(&expanded).map_err(|why| {
                format!("the ops before it can't be applied: {why} Fix them, or send this op in its own call.")
            })?;
            let texts = op.get("texts").and_then(Value::as_array);
            let texts = texts.filter(|texts| !texts.is_empty());
            let texts = texts.and_then(|texts| texts.iter().map(Value::as_str).collect());
            let texts: Vec<_> = texts.ok_or("texts must be text item ids.")?;
            put_behind(&Desk::new(project_after(project, &before)), &texts)
        };
        expanded.extend(plan().map_err(|why| at_op(index, NAME, why))?);
    }
    Ok(expanded)
}

/// The clip under the texts comes once more above them, without its background and without sound.
fn put_behind(desk: &Desk, texts: &[&str]) -> Result<Vec<Value>, String> {
    let texts = texts.iter().map(|id| {
        desk.find(id)
            .filter(|spot| spot.item.item_type == ItemType::Text)
    });
    let texts: Option<Vec<_>> = texts.collect();
    let texts = texts.ok_or("Text behind subject works on text items: pick one or more texts.")?;
    let end_of = |spot: &Spot| spot.start + spot.item.duration;
    let from = texts
        .iter()
        .map(|text| text.start)
        .fold(f64::INFINITY, f64::min);
    let to = texts.iter().map(end_of).fold(f64::NEG_INFINITY, f64::max);
    let top = texts.iter().map(|text| text.lane).min().unwrap_or_default();
    let lowest = texts.iter().map(|text| text.lane).max().unwrap_or_default();

    let project = desk.project();
    let kind_of = |item: &Item| {
        let media = item.media.as_ref()?;
        let media = project.media.iter().find(|one| one.id == *media)?;
        Some(media.kind)
    };
    let mut best: Option<(Spot, f64)> = None;
    for spot in desk.spots() {
        let is_below = spot.lane > lowest
            && spot.track.kind == TrackKind::Video
            && spot.track.hidden != Some(true);
        if !is_below
            || kind_of(spot.item) != Some(MediaKind::Video)
            || spot.item.item_type != ItemType::Clip
        {
            continue;
        }
        let overlap = to.min(end_of(&spot)) - from.max(spot.start);
        if overlap > best.as_ref().map_or(0.0, |(_, most)| *most) {
            best = Some((spot, overlap));
        }
    }
    let (clip, _) = best.ok_or("There's no video clip under that text to put it behind.")?;
    check_can_be_cut_out(project, clip.item)?;

    let mut taken = taken_ids(project);
    let track = fresh_id("cutout", &taken);
    taken.insert(track.clone());
    let copy = fresh_id(&format!("{}-cutout", clip.item.id), &taken);
    let copy = cut_out(&clip, copy);
    let name = free_name(project, "Cutout");
    Ok(vec![
        json!({
            "op": "add_track",
            "index": top,
            "track": { "id": track, "kind": "video", "name": name },
        }),
        json!({ "op": "insert_item", "track": track, "item": copy.to_value() }),
    ])
}

fn check_can_be_cut_out(project: &Project, clip: &Item) -> Result<(), &'static str> {
    let media = project.media.iter();
    let mut media = media.filter(|media| Some(&media.id) == clip.media.as_ref());
    let probe = media.next().and_then(|media| media.probe.as_ref());
    let frames = probe.and_then(|probe| probe.frames);
    if frames.is_none_or(|frames| frames == 0.0) {
        return Err("Uncut doesn't know this video's length yet, so it can't analyse it.");
    }
    if clip.reverse == Some(true) {
        return Err(
            "Background removal doesn't work on a clip that plays backwards: turn Play backwards off first.",
        );
    }
    if clip.loops == Some(true) {
        return Err("Background removal doesn't work on a looped clip: turn Loop off first.");
    }
    Ok(())
}

fn cut_out(clip: &Spot, id: Id) -> Item {
    let mut effects = clip.item.effects.clone().unwrap_or_default();
    effects.retain(|effect| effect.module != CUTOUT);
    let params = json!({ "mode": "person", "softness": 1, "shrink": 0 });
    let mut cutout = ModuleUse::new(CUTOUT.to_owned());
    cutout.params = params.as_object().cloned();
    effects.push(cutout);
    Item {
        id,
        start: Some(clip.start),
        mute: Some(true),
        effects: Some(effects),
        gap: None,
        linked_to: None,
        link: None,
        transition_in: None,
        ..Item::clone(clip.item)
    }
}

fn free_name(project: &Project, base: &str) -> String {
    let is_free = |name: &String| project.tracks.iter().all(|track| track.name != *name);
    let numbered = (2_u64..).map(|number| format!("{base} {number}"));
    let mut names = std::iter::once(base.to_owned()).chain(numbered);
    names.find(is_free).unwrap_or_default()
}
