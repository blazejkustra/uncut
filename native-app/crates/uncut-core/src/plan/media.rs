use std::collections::HashSet;

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::to_fixed;
use uncut_model::{
    DeleteItem, DeleteMedia, Frame, Id, Item, ItemType, JsonField, Object, Project, Track,
    TrackKind,
};

use super::desk::{Desk, Spot};
use super::fields::Fields;
use super::{GONE, Plan, Planned, drop_transitions};
use crate::arrange::pass_on_gaps;
use crate::captions::without_media;
use crate::edit::uses_media;
use crate::source::known_length;

/// A media and what uses it, taken away.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaRemoval {
    pub plan: Plan,
    /// How many items go with it.
    pub items: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitMode {
    Trim,
    Loop,
    Same,
}

impl FitMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Trim => "trim",
            Self::Loop => "loop",
            Self::Same => "same",
        }
    }
}

/// A sound made as long as the video.
#[derive(Clone, Debug, PartialEq)]
pub struct Fitted {
    pub plan: Plan,
    pub mode: FitMode,
}

/// The media that the timeline uses.
pub fn used_media(project: &Project) -> HashSet<Id> {
    let mut used = HashSet::new();
    for item in project.tracks.iter().flat_map(|track| &track.items) {
        let shown = item.media.as_deref().filter(|id| !id.is_empty());
        let named = shown.into_iter().chain(item.captioned_media());
        used.extend(named.map(str::to_owned));
        if let Some(props) = &item.props {
            collect_references(props, &mut used);
        }
    }
    used
}

/// The media that an element shows: every `{ media: id }` in its props.
fn collect_references(props: &Object, used: &mut HashSet<Id>) {
    if let (1, Some(Value::String(id))) = (props.len(), props.get("media")) {
        used.insert(id.clone());
    }
    for value in props.values() {
        collect_from(value, used);
    }
}

fn collect_from(value: &Value, used: &mut HashSet<Id>) {
    match value {
        Value::Object(object) => collect_references(object, used),
        Value::Array(list) => list.iter().for_each(|value| collect_from(value, used)),
        _ => {}
    }
}

impl Desk {
    /// The items that use a media, in track order.
    pub fn uses_of(&self, media: &str) -> Vec<Spot<'_>> {
        let uses = self.spots();
        uses.filter(|spot| uses_media(spot.item, media)).collect()
    }

    /// Takes a media out of the project with everything on the timeline that uses it. Clips after a
    /// removed one on the main track close up. The file stays.
    pub fn remove_media(&self, media: &str) -> Planned<MediaRemoval> {
        let media = self.media(media);
        let media = media.ok_or("That media isn't in the project any more.")?;
        let uses = self.uses_of(&media.id);
        if let Some(locked) = uses.iter().find(|spot| spot.is_locked()) {
            let what = if locked.track.locked == Some(true) {
                "track"
            } else {
                "item"
            };
            return Err(format!(
                "{} is used by a locked {what}. Unlock it to remove the media.",
                media.name
            ));
        }
        let shortened = |spot: &Spot| without_media(spot.item, &media.id);
        let shorter: Vec<_> = uses.iter().filter_map(shortened).collect();
        let uses: Vec<_> = uses
            .into_iter()
            .filter(|spot| shortened(spot).is_none())
            .collect();
        let gone: HashSet<_> = uses.iter().map(|spot| spot.item.id.as_str()).collect();
        let after = uses.iter().filter(|spot| spot.is_main());
        let after = after.filter_map(Spot::next);
        let after = after.filter(|item| !gone.contains(item.id.as_str()));
        let mut ops = drop_transitions(after.map(|item| &**item));
        let delete = |spot: &Spot| DeleteItem::new(spot.item.id.clone()).into();
        ops.extend(uses.iter().map(delete));
        ops.extend(shorter);
        if let Some(main) = self.project().main_track() {
            ops.extend(pass_on_gaps(main, &gone));
        }
        ops.push(DeleteMedia::new(media.id.clone()).into());
        let with = match uses.len() {
            0 => String::new(),
            1 => " (and 1 item using it)".to_owned(),
            count => format!(" (and {count} items using it)"),
        };
        Ok(MediaRemoval {
            plan: Plan::new(ops, format!("Remove {} from the project{with}", media.name)),
            items: uses.len(),
        })
    }

    /// Where the picture ends: the last frame of a picture or a text.
    pub fn video_end(&self) -> Frame {
        let is_seen = |spot: &Spot| {
            spot.track.kind != TrackKind::Audio && spot.item.item_type != ItemType::Captions
        };
        let seen = self.spots().filter(is_seen);
        seen.map(|spot| spot.end()).fold(0.0, f64::max)
    }

    /// Makes a sound last from where it starts to the end of the picture, looped when its media is
    /// too short for that, with a fade out.
    pub fn fit_to_video(&self, item: &str) -> Planned<Fitted> {
        let spot = self.find(item).ok_or(GONE)?;
        let item = spot.item;
        if item.item_type != ItemType::Audio || spot.is_main() {
            return Err("Only a sound on an audio track can be fitted to the video.".to_owned());
        }
        if spot.is_locked() {
            return Err("The sound is locked. Unlock it to fit it to the video.".to_owned());
        }
        let media = self.media_of(item);
        let media = media.and_then(|media| Some((media, known_length(media)?)));
        let (media, length) = media.ok_or("The sound has no known length.")?;
        let end = self.video_end();
        if end <= 0.0 {
            return Err("There is no video to fit the sound to.".to_owned());
        }
        if spot.start >= end - 1.0 {
            return Err("The sound starts after the video ends.".to_owned());
        }
        if let Some(blocker) = blocker(&spot, end) {
            let seconds = to_fixed(blocker / self.fps(), 1);
            return Err(format!(
                "Another sound on this track is in the way at {seconds} s."
            ));
        }

        let duration = end - spot.start;
        let played = duration * item.speed.unwrap_or(1.0);
        let is_enough = item.in_frame.unwrap_or(0.0) + played <= length;
        let set = fitted_fields(item, duration, is_enough, self.fps()).into_object();
        let old = item.to_value();
        let is_new = |(key, value): (&String, &Value)| {
            let old = old.get(key.as_str());
            let none = &Value::Null;
            !json::equal(old.unwrap_or(none), value)
        };
        if !set.iter().any(is_new) {
            return Ok(Fitted {
                plan: Plan::new(Vec::new(), "Already fits the video"),
                mode: FitMode::Same,
            });
        }
        let mode = match is_enough {
            true if duration == item.duration => FitMode::Same,
            true => FitMode::Trim,
            false => FitMode::Loop,
        };
        let how = if is_enough { "trimmed" } else { "looped" };
        let name = item.name.as_ref().unwrap_or(&media.name);
        let seconds = to_fixed(duration / self.fps(), 1);
        let op = crate::arrange::update_item(&item.id, set);
        Ok(Fitted {
            plan: Plan::new(
                vec![op],
                format!("Fit {name} to the video ({how} to {seconds} s, fade out)"),
            ),
            mode,
        })
    }
}

/// Where another item starts that a sound would meet if it lasted to `end`.
fn blocker(spot: &Spot, end: Frame) -> Option<Frame> {
    let track: &Track = spot.track;
    let others = track.items.iter().filter(|item| item.id != spot.item.id);
    let mut spans = others.map(|item| super::room::span_of(item));
    let blocker = spans.find(|(from, to)| *from < end && *to > spot.start);
    blocker.map(|(from, _)| from)
}

/// The fade out of music fitted to the video: 2 seconds, at most a quarter of it.
pub fn fitting_fade(duration: Frame, fps: f64) -> Frame {
    f64::min(2.0 * fps, (duration / 4.0).floor())
}

fn fitted_fields(item: &Item, duration: Frame, is_enough: bool, fps: f64) -> Fields {
    let old_fade_in = item.fade_in.unwrap_or(0.0);
    let fade_out = f64::max(item.fade_out.unwrap_or(0.0), fitting_fade(duration, fps));
    let fade_in = f64::min(old_fade_in, f64::max(0.0, duration - fade_out));
    let is_set = |text: &Option<String>| text.as_ref().is_some_and(|text| !text.is_empty());
    let keys = item.gain_keys.as_deref().unwrap_or_default();
    let kept: Vec<_> = keys
        .iter()
        .filter(|key| key.frame <= duration)
        .cloned()
        .collect();
    Fields::new()
        .number("duration", duration)
        .positive("fadeOut", fade_out)
        .when(is_enough, |fields| fields.null("loop"))
        .when(!is_enough, |fields| fields.flag("loop", true))
        .when(old_fade_in != fade_in, |fields| {
            fields.positive("fadeIn", fade_in)
        })
        .when(kept.len() != keys.len(), |fields| {
            if kept.is_empty() {
                fields.null("gainKeys")
            } else {
                fields.value("gainKeys", kept.to_value())
            }
        })
        .when(is_set(&item.linked_to), |fields| fields.null("linkedTo"))
        .when(is_set(&item.link), |fields| fields.null("link"))
}
