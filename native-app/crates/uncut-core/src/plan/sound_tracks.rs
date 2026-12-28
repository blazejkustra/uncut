//! A sound track follows the footage as a whole or stays as a whole, so that no edit of the
//! pictures makes two voices speak at once.

use std::collections::{HashMap, HashSet};

use uncut_model::{Frame, Id, ItemType, Project, Track, TrackKind};

use super::desk::Desk;
use super::overlays::OverlayMove;
use super::place_take::is_voiceover;

struct Heard<'a> {
    item: &'a str,
    track: &'a str,
    start: Frame,
    end: Frame,
}

/// Takes the moves out of `moves` that make a sound land on another one, with all others on their
/// tracks. Answers with the tracks that stay.
pub(super) fn hold_sound_tracks(
    before: &Desk,
    after: &Desk,
    touched: &HashSet<&str>,
    moves: &mut Vec<OverlayMove>,
) -> HashSet<Id> {
    let mut stay = HashSet::new();
    let is_sound = |id: &str| after.find(id).is_some_and(|spot| is_sound(spot.track));
    if !moves.iter().any(|step| is_sound(&step.item)) {
        return stay;
    }
    let heard_before = heard(before, &HashMap::new());
    let together: HashSet<_> = overlaps(&heard_before).map(tracks_of).collect();
    let starts_before: HashMap<_, _> = heard_before
        .iter()
        .map(|sound| (sound.item, sound.start))
        .collect();
    loop {
        let to: HashMap<_, _> = moves
            .iter()
            .map(|step| (step.item.as_str(), step.to))
            .collect();
        let mut heard_after = heard(after, &to);
        heard_after.retain(|sound| starts_before.contains_key(sound.item));
        let lands = overlaps(&heard_after).filter(|pair| !together.contains(&tracks_of(*pair)));
        let is_in_order = |sound: &Heard| !touched.contains(sound.item);
        let turned = neighbours(heard_after.iter().filter(|sound| is_in_order(sound)))
            .filter(|(one, other)| starts_before[one.item] > starts_before[other.item]);
        let movers = lands.chain(turned).flat_map(|(one, other)| [one, other]);
        let movers = movers.filter(|sound| to.contains_key(sound.item));
        let held: HashSet<_> = movers.map(|sound| sound.track.to_owned()).collect();
        if held.is_empty() {
            return stay;
        }
        stay.extend(held);
        hold(after, moves, &mut stay);
    }
}

/// Takes the moves on the tracks that stay out, and those of what is linked to them.
fn hold(after: &Desk, moves: &mut Vec<OverlayMove>, stay: &mut HashSet<Id>) {
    loop {
        let count = moves.len();
        moves.retain(|step| {
            let own = after.find(&step.item).into_iter();
            let mut group = own.chain(after.mates(&step.item));
            let stays = group.any(|spot| stay.contains(&spot.track.id));
            let track = after.find(&step.item).map(|spot| spot.track);
            if let Some(track) = track.filter(|track| stays && is_sound(track)) {
                stay.insert(track.id.clone());
            }
            !stays
        });
        if moves.len() == count {
            return;
        }
    }
}

fn is_sound(track: &Track) -> bool {
    track.kind == TrackKind::Audio
}

/// The sounds by their start, with those of `to` where they go.
fn heard<'a>(desk: &'a Desk, to: &HashMap<&str, Frame>) -> Vec<Heard<'a>> {
    let spots = desk.spots().filter(|spot| is_sound(spot.track));
    let mut heard: Vec<_> = spots
        .map(|spot| {
            let item = spot.item.id.as_str();
            let start = to.get(item).copied().unwrap_or(spot.start);
            Heard {
                item,
                track: &spot.track.id,
                start,
                end: start + spot.item.duration,
            }
        })
        .collect();
    heard.sort_by(|one, other| one.start.total_cmp(&other.start));
    heard
}

type Pair<'a> = (&'a Heard<'a>, &'a Heard<'a>);

/// The sounds, by their start, that play at once.
fn overlaps<'a>(heard: &'a [Heard<'a>]) -> impl Iterator<Item = Pair<'a>> {
    let mut playing: Vec<&Heard> = Vec::new();
    heard.iter().flat_map(move |sound| {
        playing.retain(|earlier| earlier.end > sound.start);
        let pairs: Vec<_> = playing.iter().map(|earlier| (*earlier, sound)).collect();
        playing.push(sound);
        pairs
    })
}

/// The sounds that follow each other on a track.
fn neighbours<'a>(heard: impl Iterator<Item = &'a Heard<'a>>) -> impl Iterator<Item = Pair<'a>> {
    let mut last: HashMap<&str, &Heard> = HashMap::new();
    heard.filter_map(move |sound| {
        let earlier = last.insert(sound.track, sound)?;
        Some((earlier, sound))
    })
}

fn tracks_of<'a>((one, other): Pair<'a>) -> (&'a str, &'a str) {
    (one.track.min(other.track), one.track.max(other.track))
}

pub(super) fn why_it_stayed(project: &Project, track: &Track) -> String {
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let captions = items.filter(|item| item.item_type == ItemType::Captions);
    let spoken: HashSet<_> = captions.flat_map(|item| item.captioned_media()).collect();
    let is_spoken = |media: &Option<Id>| media.as_ref().is_some_and(|id| spoken.contains(&**id));
    match is_voiceover(&track.name) || track.items.iter().any(|item| is_spoken(&item.media)) {
        true => "The voice-over stayed where it was: it would have overlapped.".to_owned(),
        false => format!(
            "The sounds on {} stayed where they were: they would have overlapped.",
            track.name
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::{Value, json};
    use uncut_model::JsonField;

    use super::*;
    use crate::plan::Followed;

    /// Four clips, with a voice-over on its own track that goes across the first cut.
    fn film(others: &[Value]) -> Desk {
        let clip = |id: &str| json!({ "id": id, "type": "clip", "media": "m", "in": 0, "duration": 100, "mute": true });
        let title =
            json!({ "id": "title", "type": "text", "text": "Late", "start": 320, "duration": 30 });
        let voice = json!([
            sound("v1", 120, 70),
            sound("v2", 210, 50),
            sound("v3", 330, 40)
        ]);
        let mut tracks = vec![
            json!({ "id": "text", "kind": "text", "name": "Text", "items": [title] }),
            json!({ "id": "main", "kind": "video", "role": "main", "name": "Main",
                "items": [clip("a"), clip("b"), clip("c"), clip("d")] }),
            json!({ "id": "voice", "kind": "audio", "name": "Voiceover", "items": voice }),
        ];
        tracks.extend_from_slice(others);
        let project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "kind": "video", "name": "m", "path": "m.mp4",
                "probe": { "frames": 900, "hasAudio": true } }],
            "tracks": tracks,
        });
        Desk::new(Arc::new(Project::from_value(project).unwrap()))
    }

    fn sound(id: &str, start: u32, duration: u32) -> Value {
        json!({ "id": id, "type": "audio", "media": "m", "in": 0, "start": start, "duration": duration })
    }

    fn starts(desk: &Desk, followed: &Followed, items: &[&str]) -> Vec<Frame> {
        let after = Desk::new(desk.draft(&followed.plan.ops).unwrap());
        let starts = items.iter().map(|item| after.find(item).unwrap().start);
        starts.collect()
    }

    const VOICE: [&str; 4] = ["v1", "v2", "v3", "title"];
    const STAYED: &str = "The voice-over stayed where it was: it would have overlapped.";

    #[test]
    fn a_voice_over_moves_as_a_whole_or_stays_as_a_whole() {
        let desk = film(&[]);
        let delete = |id: &str| desk.following(desk.delete_closing_up(&[id.to_owned()]).unwrap());
        let first = delete("a");
        assert_eq!(starts(&desk, &first, &VOICE), [20.0, 110.0, 230.0, 220.0]);
        assert_eq!(first.left.sentence(), None);
        let second = delete("b");
        assert_eq!(starts(&desk, &second, &VOICE), [120.0, 210.0, 330.0, 220.0]);
        assert_eq!(second.left.sentence().as_deref(), Some(STAYED));
        let third = delete("c");
        assert_eq!(starts(&desk, &third, &VOICE), [120.0, 210.0, 330.0, 220.0]);
        let faster = |id: &str| {
            let plan = desk.set_speed(id, 2.0, None).unwrap().plan;
            desk.following(plan)
        };
        let over = faster("b");
        assert_eq!(starts(&desk, &over, &VOICE), [120.0, 210.0, 330.0, 270.0]);
        assert_eq!(over.left.sentence().as_deref(), Some(STAYED));
        let earlier = faster("a");
        assert_eq!(starts(&desk, &earlier, &VOICE), [70.0, 160.0, 280.0, 270.0]);
    }

    #[test]
    fn two_voices_that_spoke_in_turns_never_speak_at_once() {
        let track = |id: &str, name: &str, items: Value| json!({ "id": id, "kind": "audio", "name": name, "items": items });
        let guest = track("guest", "Guest", json!([sound("g", 300, 25)]));
        let music = track("music", "Music", json!([sound("bed", 0, 400)]));
        let desk = film(&[guest, music]);
        let delete = desk.delete_closing_up(&["b".to_owned()]).unwrap();
        let followed = desk.following(delete);
        assert_eq!(
            starts(&desk, &followed, &["v1", "v2", "v3", "g", "bed"]),
            [120.0, 210.0, 330.0, 300.0, 0.0]
        );
    }
}
