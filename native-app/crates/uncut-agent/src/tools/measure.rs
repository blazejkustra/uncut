//! `measure`: how loud the mix is by role, the colour of frames and clips, and where the content
//! of a frame lies.

use serde_json::Value;
use uncut_compat::json::stringify;
use uncut_core::effects::takes_effects;
use uncut_model::{Canvas, Frame, Id, ItemType, MediaKind, Project};

use super::arguments::{count, given, text};
use super::frames::{NOT_HERE, frames_given, last_frame};
use super::{Arguments, Call, ToolAnswer};
use crate::hosts::{Edit, Measuring, Region};

const MOST_CLIPS: usize = 6;
const NO_SOUND: &str = "Nothing sounds in the mix: no audible track has sound.";
const SMALLEST_REGION: i64 = 4;

pub async fn measure(call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().frames.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let what = match what_of(&call.arguments, &call.view.project) {
        Ok(what) => what,
        Err(why) => return ToolAnswer::refused(why),
    };
    match host.measure(Edit::of(&call.view), what).await {
        Ok(Some(found)) => ToolAnswer::value(&found),
        Ok(None) => ToolAnswer::text(NO_SOUND),
        Err(refusal) => ToolAnswer::refused(refusal.message),
    }
}

fn what_of(arguments: &Arguments, project: &Project) -> Result<Measuring, String> {
    match text(arguments, "what") {
        Some("sound") => Ok(Measuring::Sound),
        Some("colour") => colour_of(arguments, project),
        Some("position") => Ok(Measuring::Position {
            frames: drawn(&frames_given(arguments)?, project),
            region: region_of(arguments, &project.canvas)?,
        }),
        _ => Err(r#"what must be "sound", "colour" or "position"."#.into()),
    }
}

/// A frame past the end is read as the last one.
fn drawn(frames: &[i64], project: &Project) -> Vec<Frame> {
    let last = last_frame(project);
    let frames = frames.iter().map(|frame| (*frame).min(last) as Frame);
    frames.collect()
}

fn colour_of(arguments: &Arguments, project: &Project) -> Result<Measuring, String> {
    let frames = match given(arguments, "frames") {
        None => Vec::new(),
        Some(_) => frames_given(arguments)?,
    };
    let clips = given(arguments, "items").and_then(Value::as_array);
    let clips = clips.map(Vec::as_slice).unwrap_or_default();
    if frames.is_empty() && clips.is_empty() {
        return Err("Pass frames (of the edit) or items (clip ids) to read the colour of.".into());
    }
    let clips = clips.iter().take(MOST_CLIPS);
    let clips: Result<_, _> = clips.map(|id| clip_of(project, id)).collect();
    Ok(Measuring::Colour {
        frames: drawn(&frames, project),
        clips: clips?,
    })
}

fn clip_of(project: &Project, asked: &Value) -> Result<Id, String> {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    let item = items.find(|item| asked.as_str() == Some(item.id.as_str()));
    let item = item.ok_or_else(|| {
        format!(
            "There's no item {}; project_read lists the ids.",
            stringify(asked)
        )
    })?;
    let media = item
        .media
        .as_ref()
        .filter(|_| item.item_type == ItemType::Clip);
    let media = media.and_then(|id| project.media.iter().find(|media| media.id == *id));
    let has_colour =
        media.is_some_and(|media| media.kind != MediaKind::Audio && takes_effects(media));
    match has_colour {
        true => Ok(item.id.clone()),
        false => Err(format!(
            "{} isn't a video or picture clip; read it with frames instead.",
            item.id
        )),
    }
}

fn region_of(arguments: &Arguments, canvas: &Canvas) -> Result<Region, String> {
    let Some(region) = given(arguments, "region") else {
        return Ok(Region {
            x: 0.0,
            y: 0.0,
            width: canvas.width,
            height: canvas.height,
        });
    };
    let at = |name: &str, least: i64| {
        let length = region.get(name).and_then(count);
        length.filter(|length| *length >= least).map(|it| it as f64)
    };
    let region = at("x", 0).zip(at("y", 0));
    let size = at("width", SMALLEST_REGION).zip(at("height", SMALLEST_REGION));
    let region = region.zip(size).map(|((x, y), (width, height))| Region {
        x,
        y,
        width,
        height,
    });
    let is_inside =
        |it: &Region| it.x + it.width <= canvas.width && it.y + it.height <= canvas.height;
    region.filter(is_inside).ok_or_else(|| {
        format!(
            "region must be {{x, y, width, height}}: whole canvas pixels inside {}x{}, at least 4 wide and high.",
            canvas.width, canvas.height
        )
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField;

    use super::*;

    fn project() -> Project {
        Project::from_value(json!({
            "format": "uncut/0",
            "name": "P",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [
                { "id": "m1", "kind": "video", "name": "a.mp4", "path": "/a.mp4" },
                { "id": "m2", "kind": "audio", "name": "a.wav", "path": "/a.wav" }
            ],
            "tracks": [{ "id": "v1", "kind": "video", "name": "V", "role": "main", "items": [
                { "id": "i1", "type": "clip", "media": "m1", "in": 0, "duration": 30 },
                { "id": "t1", "type": "text", "text": "Hi", "duration": 30 }
            ] }]
        }))
        .unwrap()
    }

    fn asked(arguments: Value) -> Result<Measuring, String> {
        what_of(arguments.as_object().unwrap(), &project())
    }

    #[test]
    fn what_to_measure_has_to_be_there() {
        let refused = |arguments: Value| asked(arguments).unwrap_err();
        assert!(refused(json!({})).starts_with("what must be"));
        assert!(refused(json!({ "what": "colour" })).starts_with("Pass frames"));
        let clips = |id: &str| json!({ "what": "colour", "items": [id] });
        assert!(refused(clips("t1")).starts_with("t1 isn't a video"));
        assert_eq!(
            refused(clips("no")),
            "There's no item \"no\"; project_read lists the ids."
        );
        assert!(asked(clips("i1")).is_ok());
        let region = |width: i64| json!({ "what": "position", "frames": [1], "region": { "x": 0, "y": 0, "width": width, "height": 9 } });
        assert!(asked(region(1920)).is_ok());
        assert!(refused(region(1921)).contains("inside 1920x1080"));
        assert!(refused(region(3)).starts_with("region must be"));
    }

    #[test]
    fn frames_past_the_end_are_the_last_one() {
        let asked = asked(json!({ "what": "colour", "frames": [5, 900] })).unwrap();
        let Measuring::Colour { frames, .. } = asked else {
            panic!("{asked:?}");
        };
        assert_eq!(frames, [5.0, 59.0]);
    }
}
