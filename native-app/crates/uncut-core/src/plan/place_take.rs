//! Where something recorded or generated for one moment goes: exactly there, on a track of its own
//! kind, without moving anything.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_model::{Frame, Id, Op, Project, Track, TrackKind};

use super::PlacedItem;
use super::fields::{Fields, NewTrack};
use super::room::is_free;
use crate::arrange::unique_id;

const VOICEOVER: &str = "Voiceover";
const RECORDINGS: &str = "Recordings";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeKind {
    /// A sound that was spoken against the picture.
    Voiceover,
    Video,
}

/// A media of the project, or one that the same edit adds before.
#[derive(Clone, Copy, Debug)]
pub struct Take<'a> {
    pub media: &'a str,
    pub frames: Frame,
    pub at: Frame,
    pub kind: TakeKind,
}

/// A voiceover goes on the first "Voiceover" track that is free for all of it, a picture on the
/// nearest video track above the main one. A new track is made when there is none.
pub fn place_take(
    project: &Project,
    take: Take<'_>,
    taken: &mut HashSet<Id>,
) -> (Vec<Op>, PlacedItem) {
    let start = take.at.floor().max(0.0);
    let length = take.frames.floor().max(1.0);
    let has_room = |track: &Track| track.locked != Some(true) && is_free(track, start, length);
    let tracks = &project.tracks;
    let found = match take.kind {
        TakeKind::Voiceover => tracks.iter().find(|track| {
            track.kind == TrackKind::Audio
                && !track.is_main()
                && is_voiceover(&track.name)
                && has_room(track)
        }),
        TakeKind::Video => {
            let above = tracks[..main_index(tracks)].iter().rev();
            let mut pictures = above.filter(|track| track.kind == TrackKind::Video);
            pictures.find(|track| has_room(track))
        }
    };
    let mut ops = Vec::new();
    let track = match found {
        Some(track) => track.id.clone(),
        None => {
            let (new, op) = new_track(tracks, take.kind, taken);
            ops.push(op);
            new
        }
    };
    let item_type = match take.kind {
        TakeKind::Voiceover => "audio",
        TakeKind::Video => "clip",
    };
    let item = unique_id(item_type, taken);
    let fields = Fields::new()
        .text("id", &item)
        .text("type", item_type)
        .text("media", take.media)
        .number("in", 0.0)
        .number("start", start)
        .number("duration", length);
    ops.push(fields.insert_on(&track));
    (ops, PlacedItem { item, track, start })
}

fn new_track(tracks: &[Arc<Track>], kind: TakeKind, taken: &mut HashSet<Id>) -> (Id, Op) {
    let new = match kind {
        TakeKind::Voiceover => {
            let same = tracks.iter().filter(|track| is_voiceover(&track.name));
            NewTrack {
                id: unique_id("voiceover", taken),
                kind: TrackKind::Audio,
                name: match same.count() {
                    0 => VOICEOVER.to_owned(),
                    others => format!("{VOICEOVER} {}", others + 1),
                },
            }
        }
        TakeKind::Video => NewTrack {
            id: unique_id("recordings", taken),
            kind: TrackKind::Video,
            name: RECORDINGS.to_owned(),
        },
    };
    let op = match kind {
        TakeKind::Voiceover => new.last(),
        TakeKind::Video => new.at(main_index(tracks)),
    };
    (new.id, op)
}

fn main_index(tracks: &[Arc<Track>]) -> usize {
    let main = tracks.iter().position(|track| track.is_main());
    main.unwrap_or(0)
}

/// "Voiceover 2", and not "Voiceovers".
pub(super) fn is_voiceover(name: &str) -> bool {
    let start = name.get(..VOICEOVER.len());
    let is_named = start.is_some_and(|start| start.eq_ignore_ascii_case(VOICEOVER));
    let next = name.as_bytes().get(VOICEOVER.len());
    is_named && !next.is_some_and(|next| next.is_ascii_alphanumeric() || *next == b'_')
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::JsonField;

    use super::*;
    use crate::arrange::taken_ids;

    fn project(tracks: Value) -> Project {
        let project = json!({
            "format": "uncut/0",
            "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [],
            "tracks": tracks,
        });
        Project::from_value(project).unwrap()
    }

    fn placed(project: &Project, kind: TakeKind) -> Vec<Value> {
        let take = Take {
            media: "m-take",
            frames: 60.7,
            at: 30.0,
            kind,
        };
        let (ops, _) = place_take(project, take, &mut taken_ids(project));
        ops.iter().map(JsonField::to_value).collect()
    }

    fn item(id: &str, kind: &str, start: i64) -> Value {
        json!({ "id": id, "type": kind, "media": "m", "in": 0, "start": start, "duration": 40 })
    }

    #[test]
    fn a_voiceover_gets_the_first_track_of_its_name_with_room() {
        let track = |id: &str, name: &str, items: Value| json!({ "id": id, "kind": "audio", "name": name, "items": items });
        let main =
            json!({ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] });
        let busy = track("v1", "Voiceover", json!([item("a", "audio", 80)]));
        let music = track("music", "Music", json!([]));
        let other = track("v0", "Voiceovers", json!([]));
        let project = self::project(json!([main, music, other, busy]));
        assert_eq!(
            placed(&project, TakeKind::Voiceover),
            [
                json!({ "op": "add_track", "track": { "id": "voiceover-1", "kind": "audio", "name": "Voiceover 2" } }),
                json!({ "op": "insert_item", "track": "voiceover-1", "item": {
                    "id": "audio-1", "type": "audio", "media": "m-take", "in": 0, "start": 30, "duration": 60
                } }),
            ]
        );
        let free = track("v2", "voiceover B", json!([item("b", "audio", 90)]));
        let project = self::project(json!([main, busy, free]));
        let ops = placed(&project, TakeKind::Voiceover);
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0]["track"], "v2");
    }

    #[test]
    fn a_picture_goes_right_above_the_main_track() {
        let main =
            json!({ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] });
        let locked =
            json!({ "id": "o", "kind": "video", "name": "Overlay", "locked": true, "items": [] });
        let project = self::project(json!([locked, main]));
        let ops = placed(&project, TakeKind::Video);
        assert_eq!(
            ops[0],
            json!({ "op": "add_track", "track": { "id": "recordings-1", "kind": "video", "name": "Recordings" }, "index": 1 })
        );
        assert_eq!(ops[1]["item"]["id"], "clip-1");
        let open = json!({ "id": "o", "kind": "video", "name": "Overlay", "items": [] });
        let project = self::project(json!([open, main]));
        assert_eq!(placed(&project, TakeKind::Video)[0]["track"], "o");
    }
}
