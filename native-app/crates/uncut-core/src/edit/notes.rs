use std::sync::Arc;

use uncut_compat::number::round;
use uncut_model::{Frame, Item, LostMoment, MediaKind, Project, ReviewNote, TrackKind};

use crate::plan::{Desk, Footage, Spot};
use crate::source::{known_length, media_of};

/// The project after an edit, with review notes that are still at what they are about. A note whose
/// moment isn't in the film any more stays near where it was and says so, until the moment is back.
pub(super) fn with_following_notes(before: &Arc<Project>, after: Arc<Project>) -> Arc<Project> {
    if after.review_notes.iter().flatten().next().is_none() || has_same_tracks(before, &after) {
        return after;
    }
    let (old, new) = (Desk::new(Arc::clone(before)), Desk::new(Arc::clone(&after)));
    let Some(footage) = Footage::new(&old, &new) else {
        return after;
    };
    let film = Film {
        footage,
        before: &old,
        after: &new,
    };
    let known = |note: &ReviewNote| {
        let mut notes = before.review_notes.iter().flatten();
        notes.any(|old| old.id == note.id && old.frame == note.frame)
    };
    let notes = after.review_notes.iter().flatten().map(|note| {
        let is_known = known(note);
        is_known.then(|| film.follow(note))
    });
    let moved: Vec<_> = notes.collect();
    let mut after = after;
    let notes = Arc::make_mut(&mut after).review_notes.iter_mut().flatten();
    for (note, place) in notes.zip(moved) {
        if let Some((frame, lost)) = place {
            note.frame = round(frame).max(0.0);
            note.lost = lost;
        }
    }
    after
}

fn has_same_tracks(one: &Project, other: &Project) -> bool {
    let mut pairs = one.tracks.iter().zip(&other.tracks);
    one.tracks.len() == other.tracks.len() && pairs.all(|(one, other)| Arc::ptr_eq(one, other))
}

struct Film<'a> {
    footage: Footage<'a>,
    before: &'a Desk,
    after: &'a Desk,
}

impl Film<'_> {
    fn follow(&self, note: &ReviewNote) -> (Frame, Option<LostMoment>) {
        if let Some(lost) = &note.lost {
            return match self.returned(lost) {
                Some(frame) => (frame, None),
                None => (self.near(note.frame), Some(lost.clone())),
            };
        }
        let Some(old) = self.footage.clip_at(note.frame) else {
            return (self.footage.beside_clips(note.frame), None);
        };
        let moment = moment_at(self.before.project(), &old, note.frame);
        let there = self.in_same_clip(&old, note.frame, &moment);
        let there = there.or_else(|| self.is_replaced(&old, note.frame).then_some(note.frame));
        match there.or_else(|| self.returned(&moment)) {
            Some(frame) => (frame, None),
            None => (self.near(note.frame), Some(moment)),
        }
    }

    fn in_same_clip(&self, old: &Spot, frame: Frame, moment: &LostMoment) -> Option<Frame> {
        let now = self.after.find(&old.item.id)?;
        if source_of(now.item) == source_of(old.item) {
            return played_at(self.after.project(), &now, moment);
        }
        Some(now.start + (frame - old.start).min(now.item.duration - 1.0))
    }

    /// Whether a new item plays the same at a frame: the sequence that a clip went into, the clip
    /// that came out of one, the other half of a picture.
    fn is_replaced(&self, old: &Spot, frame: Frame) -> bool {
        let Some(now) = self.footage.now_at(frame) else {
            return false;
        };
        if self.before.find(&now.item.id).is_some() {
            return false;
        }
        let is_nesting = old.item.sequence.is_some() || now.item.sequence.is_some();
        let is_gone = self.after.find(&old.item.id).is_none();
        let is_same = source_of(now.item) == source_of(old.item);
        (is_nesting && is_gone) || (is_same && !self.is_timed(old.item))
    }

    fn is_timed(&self, item: &Item) -> bool {
        let media = media_of(self.before.project(), item);
        item.sequence.is_some() || media.is_some_and(|media| media.kind != MediaKind::Image)
    }

    /// Where an item plays the moment that didn't before the edit.
    fn returned(&self, moment: &LostMoment) -> Option<Frame> {
        let plays = |desk: &Desk, spot: &Spot| {
            let is_seen = spot.track.kind != TrackKind::Audio;
            is_seen
                .then(|| played_at(desk.project(), spot, moment))
                .flatten()
        };
        let is_new = |spot: &Spot| {
            let old = self.before.find(&spot.item.id);
            old.and_then(|old| plays(self.before, &old)).is_none()
        };
        let found = self.after.spots().filter(is_new);
        let found = found.filter_map(|spot| Some((!spot.is_main(), plays(self.after, &spot)?)));
        let first = found.min_by(|one, other| one.0.cmp(&other.0).then(one.1.total_cmp(&other.1)));
        first.map(|(_, frame)| frame)
    }

    /// Where to look for a moment that the film doesn't play.
    fn near(&self, frame: Frame) -> Frame {
        let Some(old) = self.footage.clip_at(frame) else {
            return self.footage.beside_clips(frame);
        };
        let Some(now) = self.after.find(&old.item.id) else {
            return self.footage.beside_deleted(frame);
        };
        let moment = moment_at(self.before.project(), &old, frame);
        let local = local_of(self.after.project(), now.item, moment.frame);
        now.start + round(local).max(0.0).min(now.item.duration - 1.0)
    }
}

/// What an item plays: a media, a sequence, else itself.
fn source_of(item: &Item) -> Option<&str> {
    item.media.as_deref().or(item.sequence.as_deref())
}

/// The frame of its source at a frame of an item that counts from its end when it plays backwards,
/// and the way back.
fn mirrored(project: &Project, item: &Item, frame: Frame) -> Frame {
    let media = media_of(project, item).filter(|_| item.is_reversed());
    let length = media.and_then(known_length);
    length.map_or(frame, |length| length - 1.0 - frame)
}

fn moment_at(project: &Project, spot: &Spot, frame: Frame) -> LostMoment {
    let source = source_of(spot.item).unwrap_or(&spot.item.id);
    let played = spot.item.source_frames(frame - spot.start);
    let played = spot.item.in_frame.unwrap_or(0.0) + played;
    LostMoment::new(source.to_owned(), mirrored(project, spot.item, played))
}

fn local_of(project: &Project, item: &Item, frame: Frame) -> Frame {
    let played = mirrored(project, item, frame);
    item.local_frame(played - item.in_frame.unwrap_or(0.0))
}

fn played_at(project: &Project, spot: &Spot, moment: &LostMoment) -> Option<Frame> {
    let source = source_of(spot.item).unwrap_or(&spot.item.id);
    let local = local_of(project, spot.item, moment.frame);
    let is_played = (-0.5..spot.item.duration).contains(&local);
    let is_there = moment.source == source && is_played;
    is_there.then(|| spot.start + round(local).max(0.0).min(spot.item.duration - 1.0))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use uncut_model::{JsonField as _, Op};

    use super::*;
    use crate::edit::apply_unchecked;

    /// Clips of 90, 150 and 210 frames, and notes at frames 60, 100 and 400.
    fn film() -> Arc<Project> {
        let clip = |id: &str, from: i64, duration: i64| json!({ "id": id, "type": "clip", "media": "m", "in": from, "duration": duration });
        let note = |frame: i64| json!({ "id": format!("n{frame}"), "frame": frame, "text": "x" });
        let project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "name": "m", "kind": "video", "path": "m.mp4", "probe": { "frames": 10000 } }],
            "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main",
                "items": [clip("a", 0, 90), clip("b", 1000, 150), clip("c", 2000, 210)] }],
            "reviewNotes": [note(60), note(100), note(400)],
        });
        Arc::new(Project::from_value(project).unwrap())
    }

    fn after(project: &Arc<Project>, ops: Value) -> Arc<Project> {
        apply_unchecked(project, &Vec::<Op>::from_value(ops).unwrap()).unwrap()
    }

    fn frames(project: &Project) -> Vec<Frame> {
        let notes = project.review_notes.iter().flatten();
        notes.map(|note| note.frame).collect()
    }

    fn lost(project: &Project) -> Vec<bool> {
        let notes = project.review_notes.iter().flatten();
        notes.map(|note| note.lost.is_some()).collect()
    }

    #[test]
    fn notes_stay_at_their_moment_through_edits() {
        let film = film();
        let split = json!([{ "op": "split_item", "item": "b", "at": 5, "newId": "b2" },
            { "op": "delete_item", "item": "b" }]);
        let faster =
            json!([{ "op": "update_item", "item": "a", "set": { "speed": 2, "duration": 45 } }]);
        let first = json!([{ "op": "move_item", "item": "c", "index": 0 }]);
        let backwards =
            json!([{ "op": "update_item", "item": "a", "set": { "reverse": true, "in": 9910 } }]);
        let nest =
            json!([{ "op": "nest_items", "items": ["a", "b"], "sequence": "s", "item": "n" }]);
        for (ops, expected) in [
            (split, [60.0, 95.0, 395.0]),
            (faster, [30.0, 55.0, 355.0]),
            (first, [270.0, 310.0, 160.0]),
            (backwards, [29.0, 100.0, 400.0]),
            (nest, [60.0, 100.0, 400.0]),
        ] {
            let edited = after(&film, ops.clone());
            assert_eq!(frames(&edited), expected, "{ops}");
            assert_eq!(lost(&edited), [false; 3], "{ops}");
        }
    }

    #[test]
    fn a_note_whose_shot_is_gone_says_so_until_it_is_back() {
        let film = film();
        let cut = after(&film, json!([{ "op": "delete_item", "item": "a" }]));
        assert_eq!(frames(&cut), [0.0, 10.0, 310.0]);
        assert_eq!(lost(&cut), [true, false, false]);
        let clip = json!({ "id": "again", "type": "clip", "media": "m", "in": 30, "duration": 60 });
        let insert = json!([{ "op": "insert_item", "track": "main", "index": 2, "item": clip }]);
        let back = after(&cut, insert);
        assert_eq!(frames(&back), [390.0, 10.0, 310.0]);
        assert_eq!(lost(&back), [false; 3]);
    }
}
