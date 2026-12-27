//! The part of the timeline that an export or a review is about: the section of a marker, up to the
//! next one, or frames from and to.

use serde_json::Value;
use uncut_compat::json::to_text;
use uncut_compat::text::trim;
use uncut_model::{Frame, Marker, Project};

use super::Arguments;
use super::arguments::{given, whole};
use super::outline::end_of;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TimelineRange {
    pub from: Frame,
    /// The first frame after it.
    pub to: Frame,
    pub marker: Option<String>,
}

impl TimelineRange {
    /// What the exports of a turn are counted by.
    pub fn key_of(range: Option<&Self>) -> String {
        match range {
            None => "all".to_string(),
            Some(range) => match &range.marker {
                Some(marker) => format!("marker:{}", marker.to_lowercase()),
                None => format!("frames:{}-{}", range.from, range.to),
            },
        }
    }
}

fn label(marker: &Marker) -> &str {
    trim(marker.label.as_deref().unwrap_or_default())
}

fn section(project: &Project, asked: &str) -> Result<TimelineRange, String> {
    let mut markers: Vec<_> = project.markers.iter().flatten().collect();
    markers.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let asked_name = asked.to_lowercase();
    let is_named = |marker: &&&Marker| label(marker).to_lowercase() == asked_name;
    let named: Vec<_> = markers.iter().filter(is_named).collect();
    let start = match named.as_slice() {
        [only] => **only,
        [] => {
            let known = markers.iter().map(|marker| label(marker));
            let known = known.filter(|label| !label.is_empty());
            let known: Vec<_> = known.map(|label| format!("\"{label}\"")).collect();
            let known = match known.is_empty() {
                true => "the timeline has no named markers".to_string(),
                false => format!("the markers: {}", known.join(", ")),
            };
            return Err(format!("No marker is named \"{asked}\" ({known})."));
        }
        several => {
            let count = several.len();
            return Err(format!(
                "{count} markers are named \"{asked}\": give each video's marker its own name."
            ));
        }
    };
    let end = end_of(project);
    let next = markers.iter().find(|marker| marker.frame > start.frame);
    let to = next.map_or(end, |next| next.frame.min(end));
    if to <= start.frame {
        return Err(format!(
            "The marker \"{asked}\" is at the end of the timeline: its section is empty."
        ));
    }
    Ok(TimelineRange {
        from: start.frame,
        to,
        marker: Some(label(start).to_string()),
    })
}

/// None for the whole timeline.
pub(super) fn asked(
    project: &Project,
    arguments: &Arguments,
) -> Result<Option<TimelineRange>, String> {
    let (from, to) = (given(arguments, "from"), given(arguments, "to"));
    let has_frames = from.is_some() || to.is_some();
    if let Some(marker) = given(arguments, "marker") {
        if has_frames {
            return Err("Pass marker or from and to, not both.".into());
        }
        let marker = marker
            .as_str()
            .map(trim)
            .filter(|marker| !marker.is_empty());
        let marker = marker.ok_or("marker must be a marker's label.")?;
        return section(project, marker).map(Some);
    }
    if !has_frames {
        return Ok(None);
    }
    let frame = |value: Option<&Value>| value.and_then(whole).map(|frame| frame as f64);
    let (Some(first), Some(last)) = (frame(from), frame(to)) else {
        return Err("from and to must both be frame numbers.".into());
    };
    let end = end_of(project);
    let range = TimelineRange {
        from: first.max(0.0),
        to: last.min(end),
        marker: None,
    };
    if range.to <= range.from {
        return Err(format!(
            "Frames {} to {} hold nothing: the timeline is {end} frames long.",
            to_text(from.unwrap_or(&Value::Null)),
            to_text(to.unwrap_or(&Value::Null))
        ));
    }
    Ok(Some(range))
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField;

    use super::*;

    fn range(arguments: Value) -> Result<Option<TimelineRange>, String> {
        let project = Project::from_value(json!({
            "format": "uncut/0", "name": "A", "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "m", "path": "m.mp4" }],
            "tracks": [{ "id": "v", "kind": "video", "name": "V", "role": "main", "items": [
                { "id": "c", "type": "clip", "media": "m", "in": 0, "duration": 300 },
            ] }],
            "markers": [
                { "frame": 200, "label": "Two" }, { "frame": 0, "label": " One " },
                { "frame": 300, "label": "End" }, { "frame": 310, "label": "end" },
            ],
        }));
        asked(&project.unwrap(), arguments.as_object().unwrap())
    }

    #[test]
    fn a_marker_names_the_part_up_to_the_next_one() {
        let one = range(json!({ "marker": "one" })).unwrap().unwrap();
        assert_eq!((one.from, one.to), (0.0, 200.0));
        assert_eq!(TimelineRange::key_of(Some(&one)), "marker:one");
        for wrong in ["three", "end", " "] {
            assert!(range(json!({ "marker": wrong })).is_err(), "{wrong}");
        }
    }

    #[test]
    fn frames_stay_on_the_timeline() {
        let part = range(json!({ "from": -5, "to": 900 })).unwrap().unwrap();
        assert_eq!(TimelineRange::key_of(Some(&part)), "frames:0-300");
        assert_eq!(range(json!({})).unwrap(), None);
        for wrong in [
            json!({ "from": 5 }),
            json!({ "from": 10, "to": 5 }),
            json!({ "from": 0, "marker": "one" }),
        ] {
            assert!(range(wrong.clone()).is_err(), "{wrong}");
        }
    }
}
