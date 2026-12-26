//! What the timeline asks to draw itself: gaps, cuts, snap targets, keys, names.

use std::sync::Arc;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_core::edit::FrameRange;
use uncut_core::keys::KeyProperty;
use uncut_core::plan::{
    Copied, Cut, CutFit, Gap, KeyState, LEAST_BEAT_PIXELS, RetimedGraphic, Spot, drift_label,
    item_name, key_ease, key_frames, level_at_height, level_height, media_second_at, retime_notes,
    shown_order, track_codes, used_media, volume_at, with_graphic_retime,
};
use uncut_model::{Frame, Id, Item, ItemType, JsonField, Track};

use super::Planner;
use super::done::order;
use super::input::{Gesture, ids, numbers, read, text};
use super::shown::{frame, snapped};

pub const QUESTIONS: &[(&str, Planner)] = &[
    ("plan.gaps", gaps),
    ("plan.cuts", cuts),
    ("plan.selection", selection),
    ("plan.snapping", snapping),
    ("plan.copy", |g| {
        Ok(g.desk.copy(&g.ids("items")?).iter().map(copied).collect())
    }),
    ("plan.editPoints", edit_points),
    ("plan.keys", keys),
    ("plan.volumeLine", volume_line),
    ("plan.links", links),
    ("plan.names", names),
    ("plan.mediaUse", media_use),
    ("plan.canGoBehind", |g| {
        let spots = g.desk.spots();
        Ok(spots
            .map(|spot| g.desk.can_go_behind(&spot.item.id))
            .collect())
    }),
    ("plan.retimeGraphics", retime_graphics),
    ("plan.views", views),
];

fn frames(frames: impl IntoIterator<Item = Frame>) -> Value {
    frames.into_iter().map(number).collect()
}

fn gap(gap: Gap) -> Value {
    json!({ "track": gap.track, "from": number(gap.from), "to": number(gap.to), "next": gap.next })
}

fn gaps(g: &Gesture) -> Result<Value> {
    let at = numbers(g.input, "frames")?;
    let of_track = |track: &Arc<Track>| {
        let at = at.iter().map(|at| g.desk.gap_at(&track.id, *at).map(gap));
        let before = track.items.iter();
        let before = before.map(|item| g.desk.gap_before(&track.id, &item.id).map(gap));
        json!({
            "all": g.desk.gaps(&track.id).into_iter().map(gap).collect::<Value>(),
            "at": at.collect::<Vec<_>>(),
            "before": before.collect::<Vec<_>>(),
        })
    };
    Ok(g.desk.project().tracks.iter().map(of_track).collect())
}

fn cut(cut: Cut) -> Value {
    json!({ "item": cut.item, "previous": cut.previous, "index": cut.index, "frame": number(cut.frame) })
}

fn cut_fit(fit: CutFit) -> Value {
    match fit {
        CutFit::Fits { most, is_shortened } => {
            json!({ "fits": true, "max": number(most), "clamped": is_shortened })
        }
        CutFit::Misfit { short, problem } => {
            json!({ "fits": false, "short": short, "problem": problem })
        }
    }
}

fn cuts(g: &Gesture) -> Result<Value> {
    let modules = g.ids("modules")?;
    let wanted = Some(g.number("wanted")?);
    let cuts = g.desk.cuts();
    let fits = cuts.iter().flat_map(|cut| {
        let of = |module: &Id| cut_fit(g.desk.cut_fit(&cut.item, module, wanted));
        modules.iter().map(of).collect::<Vec<_>>()
    });
    Ok(json!({
        "fits": fits.collect::<Vec<_>>(),
        "cuts": cuts.into_iter().map(cut).collect::<Value>(),
        "nearest": g.desk.nearest_cut(g.number("frame")?).map(cut),
    }))
}

fn selection(g: &Gesture) -> Result<Value> {
    let items = g.ids("items")?;
    let mates = |id: &Id| g.desk.find(id).map(|_| g.desk.with_mates(id));
    Ok(json!({
        "withGroups": g.desk.with_groups(&items),
        "isLinkSelection": g.desk.is_link_selection(&items),
        "withMates": items.iter().map(mates).collect::<Vec<_>>(),
    }))
}

fn snapping(g: &Gesture) -> Result<Value> {
    let snapping = g.snapping()?.context("snap is given")?;
    let beats = snapping.beats();
    let beats = beats.as_ref();
    let playhead = snapping.playhead;
    let moving = g.ids("moving")?.into_iter().collect();
    let trims = g.input["trims"].as_array().context("trims is a list")?;
    let trimming = trims.iter().map(|trim| {
        let (item, edge) = (text(trim, "item")?, read(&trim["edge"])?);
        Ok(frames(
            g.desk.trim_snap_targets(playhead, item, edge, beats),
        ))
    });
    let shown = |spot: Spot| match beats {
        Some(beats) => frames(g.desk.visible_beats(spot.item, beats, LEAST_BEAT_PIXELS)),
        None => json!([]),
    };
    let at = g.number("frame")?;
    Ok(json!({
        "moving": frames(g.desk.snap_targets(playhead, &moving, beats)),
        "trimming": trimming.collect::<Result<Vec<_>>>()?,
        "playhead": snapped(g.desk.snap_playhead(at, beats, snapping.threshold)),
        "beats": g.desk.spots().map(shown).collect::<Value>(),
    }))
}

fn copied(copied: &Copied) -> Value {
    json!({
        "item": copied.item.to_value(),
        "track": copied.track,
        "kind": copied.kind.to_value(),
        "main": copied.is_main,
        "offset": number(copied.offset),
    })
}

fn edit_points(g: &Gesture) -> Result<Value> {
    let at = numbers(g.input, "frames")?;
    let next = at.iter().map(|at| frame(g.desk.next_edit_point(*at)));
    let previous = at.iter().map(|at| frame(g.desk.previous_edit_point(*at)));
    Ok(json!({
        "all": frames(g.desk.edit_points()),
        "next": next.collect::<Value>(),
        "previous": previous.collect::<Value>(),
    }))
}

fn keys(g: &Gesture) -> Result<Value> {
    let keyed = g.desk.spots().filter(|spot| spot.item.keys.is_some());
    let (at, items) = (g.number("frame")?, g.ids("items")?);
    Ok(json!({
        "items": keyed.map(|spot| keys_of(spot.item)).collect::<Value>(),
        "next": frame(g.desk.next_key(at, &items)),
        "previous": frame(g.desk.previous_key(at, &items)),
    }))
}

fn keys_of(item: &Item) -> Value {
    let all = key_frames(item);
    let state = |at: Frame| {
        KeyProperty::ALL.map(|property| match KeyState::of(item, property, at) {
            KeyState::On => "on",
            KeyState::Keyed => "keyed",
            KeyState::None => "none",
        })
    };
    let eases = all.iter();
    let eases = eases.map(|at| key_ease(item, *at).map(|ease| ease.to_value()));
    let states = all.iter().copied().chain([3.0]);
    json!({
        "eases": eases.collect::<Vec<_>>(),
        "states": states.map(state).collect::<Vec<_>>(),
        "frames": frames(all),
    })
}

fn volume_line(g: &Gesture) -> Result<Value> {
    let item = g.desk.find(g.item()?).context("an item of the project")?;
    let read = |key: &str| numbers(g.input, key);
    let volumes = read("locals")?.into_iter();
    Ok(json!({
        "volumes": frames(volumes.map(|local| volume_at(item.item, local))),
        "heights": frames(read("levels")?.into_iter().map(level_height)),
        "levels": frames(read("heights")?.into_iter().map(level_at_height)),
    }))
}

fn links(g: &Gesture) -> Result<Value> {
    let drift = |spot: Spot| {
        let drift = g.desk.drift(&spot.item.id)?;
        Some(json!({ "drift": number(drift), "label": drift_label(drift) }))
    };
    Ok(g.desk.spots().map(drift).collect::<Vec<_>>().into())
}

fn names(g: &Gesture) -> Result<Value> {
    let project = g.desk.project();
    let shown = shown_order(&project.tracks).into_iter();
    let shown = shown.map(|lane| project.tracks[lane].id.clone());
    let items = g.desk.spots().map(|spot| item_name(project, spot.item));
    Ok(json!({
        "items": items.collect::<Vec<_>>(),
        "tracks": shown.collect::<Vec<_>>(),
        "codes": track_codes(&project.tracks),
    }))
}

fn media_use(g: &Gesture) -> Result<Value> {
    let project = g.desk.project();
    let mut used: Vec<Id> = used_media(project).into_iter().collect();
    used.sort_by(|one, other| one.encode_utf16().cmp(other.encode_utf16()));
    let uses = project.media.iter().map(|media| -> Value {
        let uses = g.desk.uses_of(&media.id).into_iter();
        uses.map(|spot| spot.item.id.clone()).collect()
    });
    Ok(json!({
        "used": used,
        "uses": uses.collect::<Value>(),
        "videoEnd": number(g.desk.video_end()),
    }))
}

fn retime_graphics(g: &Gesture) -> Result<Value> {
    let ops = g.input["ops"].as_array().context("ops is a list")?;
    let ops = ops.iter().map(read).collect::<Result<_>>()?;
    let project = g.desk.project();
    let retimed = with_graphic_retime(project, ops);
    let ops: Vec<Value> = retimed.ops.iter().map(JsonField::to_value).collect();
    let graphic = |graphic: &RetimedGraphic| {
        json!({ "id": graphic.id, "src": graphic.src, "frames": number(graphic.frames),
            "cuts": graphic.cuts, "at": number(graphic.at) })
    };
    Ok(json!({
        "order": order(&ops),
        "ops": ops,
        "graphics": retimed.graphics.iter().map(graphic).collect::<Value>(),
        "notes": retime_notes(&retimed.graphics, project.canvas.fps),
    }))
}

fn views(g: &Gesture) -> Result<Value> {
    let marks = &g.input["marks"];
    let marks = (marks[0].as_f64(), marks[1].as_f64());
    let selected = ids(g.input, "selected")?;
    let mut views = json!({ "slips": slips(g)?, "seconds": seconds(g)? });
    let range = |range: FrameRange| json!({ "from": number(range.from), "to": number(range.to) });
    if let Some(marks) = g.desk.marked_span(marks) {
        views["marks"] = range(marks);
    }
    if let Some(selection) = g.desk.span_of_items(&selected) {
        views["selection"] = range(selection);
    }
    Ok(views)
}

fn slips(g: &Gesture) -> Result<Value> {
    let (slips, starts) = (numbers(g.input, "slips")?, numbers(g.input, "starts")?);
    let window = |spot: Spot| {
        let window = g.desk.slip_window(&spot.item.id)?;
        let mut shown = json!({
            "total": number(window.media_length),
            "from": number(window.from),
            "span": number(window.length),
            "lo": number(window.earliest),
            "hi": number(window.latest),
            "windows": frames(slips.iter().map(|by| window.start_at(*by))),
            "offsets": frames(starts.iter().map(|start| window.slip_to(*start))),
        });
        if let Some(problem) = window.problem {
            shown["readOnly"] = problem.into();
        }
        Some(shown)
    };
    Ok(g.desk.spots().map(window).collect::<Vec<_>>().into())
}

fn seconds(g: &Gesture) -> Result<Value> {
    let shares = numbers(g.input, "shares")?;
    let fps = g.desk.project().canvas.fps;
    let clips = g.desk.spots();
    let clips = clips.filter(|spot| spot.item.item_type == ItemType::Clip);
    let of_clip = |spot: Spot| {
        let probe = g
            .desk
            .media_of(spot.item)
            .and_then(|media| media.probe.as_ref());
        let length = probe.and_then(|probe| probe.frames).unwrap_or(0.0) / fps;
        frames(
            shares
                .iter()
                .map(|share| media_second_at(spot.item, fps, *share, length)),
        )
    };
    Ok(clips.map(of_clip).collect())
}
