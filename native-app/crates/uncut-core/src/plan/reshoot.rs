//! A recording made again in the place of the one that is there.

use uncut_compat::number::to_fixed;
use uncut_model::{
    DeleteItem, Edge, Frame, Id, Item, ItemType, JsonField, MediaKind, MediaProbe, MediaSource, Op,
    Project, Track, TrimItem, UpdateMedia,
};

use super::fields::Fields;

/// What a clip does that needs more than the new take has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overrun {
    #[default]
    Trim,
    Hold,
}

#[derive(Clone, Debug)]
pub struct NewTake {
    /// As the project stores it.
    pub path: String,
    pub probe: MediaProbe,
    pub name: Option<String>,
    pub source: Option<MediaSource>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reshoot {
    pub ops: Vec<Op>,
    /// What the edit does to clips, in sentences.
    pub warnings: Vec<String>,
}

/// Gives a media another file. What would run past its end is cut there or stays on its last
/// picture.
pub fn plan_reshoot(
    project: &Project,
    media: &str,
    take: &NewTake,
    overrun: Overrun,
) -> Result<Reshoot, String> {
    let known = project.media.iter().find(|known| known.id == media);
    let known = known.ok_or_else(|| format!("There's no media {media} in the project."))?;
    let mut set = Fields::new()
        .text("path", &take.path)
        .value("probe", take.probe.to_value());
    if let Some(name) = &take.name {
        set = set.text("name", name);
    }
    if let Some(source) = &take.source {
        set = set.value("source", source.to_value());
    }
    let mut plan = Reshoot {
        ops: vec![UpdateMedia::new(known.id.clone(), set.into_object()).into()],
        warnings: Vec::new(),
    };
    let sequences = project.sequences.iter().flatten();
    let tracks = project
        .tracks
        .iter()
        .chain(sequences.flat_map(|sequence| &sequence.tracks));
    let ending = Ending {
        take,
        overrun,
        fps: project.canvas.fps,
        is_still: known.kind == MediaKind::Image,
    };
    for item in items_of(tracks.map(|track| &**track), &known.id) {
        if let Some((op, warning)) = ending.of(item) {
            plan.ops.push(op);
            plan.warnings.push(warning);
        }
    }
    Ok(plan)
}

fn items_of<'a>(
    tracks: impl Iterator<Item = &'a Track>,
    media: &'a Id,
) -> impl Iterator<Item = &'a Item> {
    let items = tracks.flat_map(|track| &track.items).map(|item| &**item);
    items.filter(move |item| item.media.as_ref() == Some(media))
}

struct Ending<'a> {
    take: &'a NewTake,
    overrun: Overrun,
    fps: f64,
    is_still: bool,
}

impl Ending<'_> {
    fn of(&self, item: &Item) -> Option<(Op, String)> {
        let label = format!("{} {}", item.item_type, item.id);
        let is_clip = item.item_type == ItemType::Clip;
        if item.item_type == ItemType::Audio && self.take.probe.has_audio == Some(false) {
            let warning = format!("The new take has no sound, so {label} (its sound) was removed.");
            return Some((DeleteItem::new(item.id.clone()).into(), warning));
        }
        let frames = self.take.probe.frames.filter(|frames| *frames > 0.0)?;
        let is_held = is_clip && item.hold == Some(true);
        if self.is_still || is_held || item.loops == Some(true) {
            return None;
        }
        let from = item.in_frame.unwrap_or(0.0);
        let used = from + item.source_span();
        if used <= frames {
            return None;
        }
        let fits = item.local_frame(frames - from).floor();
        if is_clip && (self.overrun == Overrun::Hold || fits < 1.0) {
            let missing = self.seconds(used - frames);
            return Some((
                Fields::new().flag("hold", true).update(&item.id),
                format!(
                    "The new take is {missing} shorter than {label} needs, so it holds the take's last frame for the rest."
                ),
            ));
        }
        if fits < 1.0 {
            let warning =
                format!("The new take ends before {label} starts in it, so {label} was removed.");
            return Some((DeleteItem::new(item.id.clone()).into(), warning));
        }
        let cut = item.duration - fits;
        let warning = format!(
            "The new take is shorter, so {label} was trimmed by {} to end with it.",
            self.seconds(cut)
        );
        Some((
            TrimItem::new(item.id.clone(), Edge::End, cut).into(),
            warning,
        ))
    }

    fn seconds(&self, frames: Frame) -> String {
        format!("{} s", to_fixed(frames / self.fps, 1))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::JsonField;

    use super::*;

    #[test]
    fn a_shorter_take_ends_its_clips_or_holds_its_last_picture() {
        let project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1080, "height": 1920, "fps": 30 },
            "media": [{ "id": "demo", "kind": "video", "name": "Demo", "path": "media/a.mp4" }],
            "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                { "id": "one", "type": "clip", "media": "demo", "in": 0, "start": 0, "duration": 60 },
                { "id": "two", "type": "clip", "media": "demo", "in": 30, "start": 60, "duration": 90 },
            ] }],
        });
        let project = Project::from_value(project).unwrap();
        let probe =
            json!({ "width": 1080, "height": 1920, "fps": 30, "frames": 90, "hasAudio": false });
        let take = NewTake {
            path: "media/b.mp4".to_owned(),
            probe: MediaProbe::from_value(probe).unwrap(),
            name: None,
            source: None,
        };
        let ops = |overrun| {
            let plan = plan_reshoot(&project, "demo", &take, overrun).unwrap();
            assert_eq!(plan.warnings.len(), 1, "{:?}", plan.warnings);
            plan.ops
                .iter()
                .map(JsonField::to_value)
                .collect::<Vec<Value>>()
        };
        let trimmed = ops(Overrun::Trim);
        assert_eq!(trimmed[0]["set"]["path"], "media/b.mp4");
        assert_eq!(
            (&trimmed[1]["op"], &trimmed[1]["item"]),
            (&json!("trim_item"), &json!("two"))
        );
        assert_eq!(
            trimmed[1]["frames"].as_f64().map(f64::abs),
            Some(30.0),
            "{}",
            trimmed[1]
        );
        let held = ops(Overrun::Hold);
        assert_eq!(held[1]["set"]["hold"], true);
    }
}
