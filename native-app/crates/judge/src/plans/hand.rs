//! What a hand does on the timeline.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use uncut_compat::json;
use uncut_core::arrange::taken_ids;
use uncut_core::keys::KeyProperty;
use uncut_core::plan::{
    Copied, DefaultLengths, Desk, DetachTo, Drag, ItemSwitch, LayerStep, LibrarySound,
    NewComponent, NewTrackPlace, PlaceAt, Plan, PluginLooks, Replacement, TrackSwitch, blade_frame,
    place_media, plan_for_all, text_presets,
};
use uncut_model::{Id, Item, TrackKind};

use super::Planner;
use super::input::{Gesture, number, read, text};
use super::shown::{show, snapped};

pub const PLANNERS: &[(&str, Planner)] = &[
    ("plan.move", move_item),
    ("plan.moveToNewTrack", move_to_new_track),
    ("plan.layer", move_layer),
    ("plan.moveGroup", move_group),
    ("plan.trim", trim),
    ("plan.trimGroup", |g| {
        let snap = g.trim_snap()?;
        let (edge, by) = (g.read("edge")?, g.number("by")?);
        show(g, g.desk.trim_group(g.item()?, edge, by, snap.as_ref()))
    }),
    ("plan.slip", |g| {
        let slipped = g.desk.slip(g.item()?, g.number("by")?);
        show(
            g,
            slipped.map(|mut slipped| {
                slipped.plan = alone(g, slipped.plan);
                slipped
            }),
        )
    }),
    ("plan.slipDrag", |g| {
        show(g, g.desk.slip_by_drag(g.item()?, g.number("by")?))
    }),
    ("plan.roll", |g| {
        let item = g.item()?;
        if g.desk.find(item).is_none() {
            return Ok(Value::Null);
        }
        let target = g.desk.roll_target(item, g.is("atStart"));
        show(g, g.desk.roll(&target, g.number("by")?))
    }),
    ("plan.split", |g| {
        show(g, g.desk.split(&g.ids("items")?, g.number("frame")?))
    }),
    ("plan.splitAll", |g| {
        show(g, g.desk.split_all(g.number("frame")?))
    }),
    ("plan.blade", blade),
    ("plan.delete", |g| show(g, g.desk.delete(&g.ids("items")?))),
    ("plan.deleteClosingUp", |g| {
        show(g, g.desk.delete_closing_up(&g.ids("items")?))
    }),
    ("plan.closeGap", |g| {
        show(g, g.desk.close_gap(g.text("track")?, g.text("next")?))
    }),
    ("plan.group", |g| {
        let items = g.ids("items")?;
        let is_on = g.is("on");
        show(
            g,
            if is_on {
                g.desk.group(&items)
            } else {
                g.desk.ungroup(&items)
            },
        )
    }),
    ("plan.nest", |g| show(g, g.desk.nest(&g.ids("items")?))),
    ("plan.unnest", |g| show(g, g.desk.unnest(g.item()?))),
    ("plan.setTransition", set_transition),
    ("plan.stretchTransition", |g| {
        let spot = g.desk.find(g.item()?);
        if spot.is_none_or(|spot| spot.item.transition_in.is_none()) {
            return Ok(Value::Null);
        }
        show(g, g.desk.stretch_transition(g.item()?, g.number("frame")?))
    }),
    ("plan.paste", paste),
    ("plan.duplicate", |g| {
        match g.desk.duplicate(&g.ids("items")?) {
            Some(pasted) => show(g, pasted),
            None => Ok(Value::Null),
        }
    }),
    ("plan.volume", |g| {
        show(g, g.desk.set_volume(g.item()?, g.number("db")?))
    }),
    ("plan.fade", |g| {
        let (edge, frames) = (g.read("edge")?, g.number("frames")?);
        show(g, g.desk.set_fade(g.item()?, edge, frames))
    }),
    ("plan.addVolumeKey", |g| {
        let (at, db) = (g.number("frame")?, g.some_number("db"));
        show(g, g.desk.add_volume_key(g.item()?, at, db))
    }),
    ("plan.moveVolumeKey", |g| {
        let (at, db) = (g.number("frame")?, g.number("db")?);
        show(
            g,
            g.desk.move_volume_key(g.item()?, g.index("index")?, at, db),
        )
    }),
    ("plan.removeVolumeKey", |g| {
        show(g, g.desk.remove_volume_key(g.item()?, g.index("index")?))
    }),
    ("plan.trackVolume", |g| {
        show(
            g,
            g.desk.set_track_volume(g.text("track")?, g.number("db")?),
        )
    }),
    ("plan.switchTrack", switch_track),
    ("plan.detachAudio", |g| {
        let to = DetachTo {
            id: g.some_text("id"),
            track: g.some_text("track"),
        };
        let mut taken = taken_ids(g.desk.project());
        show(g, g.desk.detach_audio(g.item()?, &mut taken, to))
    }),
    ("plan.putOnMain", |g| {
        show(g, g.desk.put_on_main(g.item()?, g.some_number("frame")))
    }),
    ("plan.link", |g| show(g, g.desk.link(&g.ids("items")?))),
    ("plan.unlink", |g| show(g, g.desk.unlink(&g.ids("items")?))),
    ("plan.moveIntoSync", |g| {
        show(g, g.desk.move_into_sync(g.item()?))
    }),
    ("plan.replaceRange", replace_range),
    ("plan.replaceMarks", |g| {
        let mark = |index: usize| g.input["marks"][index].as_f64();
        let marks = (mark(0), mark(1));
        let from = g.number("from")?;
        show(
            g,
            g.desk
                .replace_marks(g.text("media")?, marks, g.some_text("selected"), from),
        )
    }),
    ("plan.toggleKey", |g| {
        show(
            g,
            g.desk.toggle_key(
                g.item()?,
                property(g.text("property")?)?,
                g.number("frame")?,
            ),
        )
    }),
    ("plan.keyEase", |g| {
        show(
            g,
            g.desk
                .set_key_ease(g.item()?, g.number("local")?, g.read("ease")?),
        )
    }),
    ("plan.loop", |g| {
        show(g, g.desk.set_loop(g.item()?, g.is("on")))
    }),
    ("plan.hold", |g| {
        show(g, g.desk.set_hold(g.item()?, g.is("on")))
    }),
    ("plan.placeMedia", place),
    ("plan.addMedia", |g| {
        let (media, at) = (g.text("media")?, g.number("frame")?);
        show(
            g,
            g.desk
                .add_media(media, at, g.part()?, DefaultLengths::default()),
        )
    }),
    ("plan.addAtPlayhead", |g| {
        let (media, at) = (g.text("media")?, g.number("frame")?);
        show(
            g,
            g.desk.add_at_playhead(media, at, DefaultLengths::default()),
        )
    }),
    ("plan.dropMedia", |g| {
        let (media, at, track) = (g.text("media")?, g.number("frame")?, g.some_text("track"));
        show(
            g,
            g.desk
                .drop_media(media, at, track, g.part()?, DefaultLengths::default()),
        )
    }),
    ("plan.addLibrarySound", add_library_sound),
    ("plan.addText", add_text),
    ("plan.addBackground", |g| {
        let props = g.input["props"].as_object().context("props is an object")?;
        let (at, behind) = (g.number("frame")?, g.some_text("behind"));
        show(
            g,
            g.desk
                .add_background(props, at, behind, DefaultLengths::default()),
        )
    }),
    ("plan.addComponent", |g| {
        let at = g.input.get("at");
        let at = at.map(|at| Ok::<_, anyhow::Error>((number(at, "x")?, number(at, "y")?)));
        let new = NewComponent {
            component: g.text("component")?.to_owned(),
            props: g.input["props"].as_object().cloned().unwrap_or_default(),
            name: g.some_text("name").map(str::to_owned),
        };
        show(
            g,
            g.desk
                .add_component(&new, g.number("frame")?, at.transpose()?),
        )
    }),
    ("plan.setDevice", |g| {
        show(g, g.desk.set_device(g.item()?, g.text("device")?))
    }),
    ("plan.setScreen", |g| {
        show(g, g.desk.set_screen(g.item()?, g.some_text("media")))
    }),
    ("plan.alignScreen", |g| {
        show(g, g.desk.align_screen(g.item()?))
    }),
    ("plan.speedOfAll", |g| {
        let speed = g.number("speed")?;
        let one = |desk: &Desk, item: &str| {
            desk.set_speed(item, speed, None)
                .map(|retimed| retimed.plan)
        };
        let summary = |count: usize, _: &str| format!("Speed of {count} items");
        show(g, plan_for_all(&g.desk, &g.ids("items")?, one, summary))
    }),
    ("plan.renameItem", |g| {
        show(g, Ok(g.desk.rename_item(g.argument(0)?, g.argument(1)?)))
    }),
    ("plan.renameTrack", |g| {
        maybe(g, g.desk.rename_track(g.argument(0)?, g.argument(1)?))
    }),
    ("plan.renameMedia", |g| {
        maybe(g, g.desk.rename_media(g.argument(0)?, g.argument(1)?))
    }),
    ("plan.switchItem", |g| {
        let switch = match g.argument(1)? {
            "mute" => ItemSwitch::Mute,
            _ => ItemSwitch::Locked,
        };
        show(g, g.desk.switch_item(g.argument(0)?, switch))
    }),
    ("plan.replaceMedia", |g| {
        show(g, g.desk.replace_media(g.argument(0)?, g.argument(1)?))
    }),
    ("plan.removeMedia", |g| {
        show(g, g.desk.remove_media(g.argument(0)?))
    }),
    ("plan.fitToVideo", |g| {
        show(g, g.desk.fit_to_video(g.item()?))
    }),
    ("plan.addTrack", |g| {
        let kind: TrackKind = read(&g.input["with"][0])?;
        show(g, Ok(g.desk.add_track(kind, g.input["with"][1].as_str())))
    }),
    ("plan.deleteTrack", |g| {
        show(g, g.desk.delete_track(g.argument(0)?))
    }),
];

fn maybe(gesture: &Gesture, plan: Option<Plan>) -> Result<Value> {
    plan.map_or(Ok(Value::Null), |plan| show(gesture, Ok(plan)))
}

fn alone(gesture: &Gesture, plan: Plan) -> Plan {
    match gesture.item() {
        Ok(item) if gesture.is("alone") => plan.alone(item),
        _ => plan,
    }
}

/// What lies over a main clip follows it, where the window has that switched on.
pub fn overlays(gesture: &Gesture, plan: Plan) -> Plan {
    let spot = gesture.item().ok().and_then(|item| gesture.desk.find(item));
    match spot {
        Some(spot) if gesture.is("overlays") && spot.is_main() => gesture.desk.with_overlays(plan),
        _ => plan,
    }
}

fn move_item(g: &Gesture) -> Result<Value> {
    let item = g.item()?;
    let snap = g.snap(&[item])?;
    let moved = g
        .desk
        .move_item(item, g.text("track")?, g.number("start")?, snap.as_ref());
    show(
        g,
        moved.map(|mut moved| {
            moved.plan = alone(g, moved.plan);
            moved
        }),
    )
}

fn move_to_new_track(g: &Gesture) -> Result<Value> {
    let item = g.item()?;
    let place = match (g.some_text("side"), g.some_text("over")) {
        (Some("top"), _) => NewTrackPlace::Top,
        (Some(_), _) => NewTrackPlace::Bottom,
        (None, Some(over)) => {
            let spot = g.desk.find(item);
            let over = spot.and_then(|spot| g.desk.new_track_over(spot.item, over));
            let Some(over) = over else {
                return Ok(Value::Null);
            };
            NewTrackPlace::At(over)
        }
        (None, None) => bail!("a side or a track to be over"),
    };
    let snap = g.snap(&[item])?;
    show(
        g,
        g.desk
            .move_to_new_track(item, place, g.number("start")?, snap.as_ref()),
    )
}

fn move_layer(g: &Gesture) -> Result<Value> {
    let step = match g.number("step")? {
        step if step < 0.0 => LayerStep::Forward,
        _ => LayerStep::Backward,
    };
    show(g, g.desk.move_layer(g.item()?, step))
}

fn move_group(g: &Gesture) -> Result<Value> {
    let (items, lanes) = (g.ids("items")?, g.ids("lanes")?);
    let drag = Drag {
        frames: g.number("by")?,
        lanes_down: g.number("lanesDown")? as isize,
        lanes: &lanes,
    };
    let moving: Vec<&str> = items.iter().map(Id::as_str).collect();
    let snap = g.snap(&moving)?;
    show(g, g.desk.move_group(&items, &drag, snap.as_ref()))
}

fn trim(g: &Gesture) -> Result<Value> {
    let snap = g.trim_snap()?;
    let (edge, by) = (g.read("edge")?, g.number("by")?);
    let trimmed = g.desk.trim(g.item()?, edge, by, snap.as_ref());
    show(
        g,
        trimmed.map(|mut trimmed| {
            trimmed.plan = alone(g, overlays(g, trimmed.plan));
            trimmed
        }),
    )
}

fn blade(g: &Gesture) -> Result<Value> {
    let item = g.item()?;
    let at = blade_frame(g.number("frame")?, g.snap(&[item])?.as_ref());
    let split = g.desk.split_with_blade(item, at.frame, g.is("alone"));
    show(g, split.map(|split| (split, "at", snapped(at))))
}

fn set_transition(g: &Gesture) -> Result<Value> {
    let (item, to) = (g.item()?, &g.input["to"]);
    if to.is_null() {
        return show(g, g.desk.remove_transition(item));
    }
    let duration = to["duration"].as_f64();
    show(
        g,
        g.desk.set_transition(item, text(to, "module")?, duration),
    )
}

fn paste(g: &Gesture) -> Result<Value> {
    let copied = g.input["copied"].as_array().context("copied is a list")?;
    let copied: Vec<Copied> = copied.iter().map(copy_of).collect::<Result<_>>()?;
    show(g, g.desk.paste(&copied, g.number("frame")?))
}

fn copy_of(copied: &Value) -> Result<Copied> {
    Ok(Copied {
        item: read::<Item>(&copied["item"])?.into(),
        track: text(copied, "track")?.to_owned(),
        kind: read(&copied["kind"])?,
        is_main: copied["main"] == true,
        offset: number(copied, "offset")?,
    })
}

fn switch_track(g: &Gesture) -> Result<Value> {
    let switch = match g.text("flag")? {
        "hidden" => TrackSwitch::Hidden,
        "locked" => TrackSwitch::Locked,
        "mute" => TrackSwitch::Mute,
        "solo" => TrackSwitch::Solo,
        other => bail!("no such flag: {other}"),
    };
    show(g, g.desk.switch_track(g.text("track")?, switch))
}

fn replace_range(g: &Gesture) -> Result<Value> {
    let with = &g.input["with"];
    let replacement = Replacement {
        item: text(with, "item")?,
        from: number(with, "from")?,
        to: number(with, "to")?,
        media: text(with, "media")?,
        media_from: with["in"].as_f64().unwrap_or(0.0),
        id: with["id"].as_str(),
    };
    show(g, g.desk.replace_range(&replacement))
}

fn place(g: &Gesture) -> Result<Value> {
    let project = g.desk.project();
    let find = |id: &Id| {
        let media = project.media.iter().find(|media| media.id == *id);
        media
            .map(|media| &**media)
            .context("a media of the project")
    };
    let media: Vec<_> = g.ids("media")?.iter().map(find).collect::<Result<_>>()?;
    let at = PlaceAt {
        frame: g.number("frame")?,
        track: g.some_text("track"),
        image_seconds: g.number("imageSeconds")?,
        part: g.part()?,
    };
    let placement = place_media(project, &media, at, &mut taken_ids(project));
    let mut shown = show(
        g,
        placement.map(|placement| {
            let placed = placement.placed.iter().map(|placed| {
                json!({ "itemId": placed.item, "trackId": placed.track, "start": json::number(placed.start) })
            });
            let plan = Plan { ops: placement.ops, summary: String::new() };
            (plan, "placed", placed.collect::<Value>())
        }),
    )?;
    if let Some(fields) = shown.as_object_mut() {
        fields.remove("summary");
    }
    Ok(shown)
}

fn add_library_sound(g: &Gesture) -> Result<Value> {
    let sound = &g.input["sound"];
    let sound = LibrarySound {
        library_id: text(sound, "libraryId")?.to_owned(),
        name: text(sound, "name")?.to_owned(),
        path: sound["path"].as_str().map(str::to_owned),
        seconds: number(sound, "seconds")?,
        source: sound["source"].as_object().cloned(),
        is_music: sound["music"] == true,
    };
    show(g, g.desk.add_library_sound(&sound, g.number("frame")?))
}

fn add_text(g: &Gesture) -> Result<Value> {
    let presets = text_presets();
    let preset = &presets[g.index("preset")? % presets.len()];
    let at = g.input.get("at");
    let at = at.map(|at| Ok::<_, anyhow::Error>((number(at, "x")?, number(at, "y")?)));
    let looks = PluginLooks::new();
    let lengths = DefaultLengths::default();
    let added = g
        .desk
        .add_text(preset, g.number("frame")?, at.transpose()?, &looks, lengths);
    show(g, added)
}

fn property(name: &str) -> Result<KeyProperty> {
    let names = [
        "x", "y", "scale", "opacity", "maskX", "maskY", "maskW", "maskH",
    ];
    let place = names.iter().position(|known| *known == name);
    Ok(KeyProperty::ALL[place.with_context(|| format!("no such property: {name}"))?])
}
