//! Edits by hand on a small timeline. How they compare with the TypeScript app is the judge's work
//! (families plan and speed); these say what a hand gets.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::arrange::taken_ids;
use uncut_core::plan::{
    BeatMap, Beats, Desk, Drag, LayerStep, PlaceAt, Plan, Ramp, Snap, place_media,
};
use uncut_model::{Edge, Id, JsonField, Project};

/// Main: a (0 to 100) and b (100 to 160). Over them: a text at 110 to 150, a picture at 20 to 60.
/// Under them: the sound of a, linked to it, and music.
fn desk() -> Desk {
    let project = json!({
        "format": "uncut/0", "name": "Small", "textLooks": 1,
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [
            { "id": "film", "kind": "video", "name": "film.mp4", "path": "media/film.mp4",
              "probe": { "frames": 600, "fps": 30, "hasAudio": true } },
            { "id": "song", "kind": "audio", "name": "song.wav", "path": "media/song.wav",
              "probe": { "frames": 900, "hasAudio": true } },
        ],
        "tracks": [
            { "id": "text", "kind": "text", "name": "Text", "items": [
                { "id": "title", "type": "text", "text": "Hello", "start": 110, "duration": 40 }] },
            { "id": "over", "kind": "video", "name": "Video 2", "items": [
                { "id": "cover", "type": "clip", "media": "film", "in": 300, "start": 20, "duration": 40 }] },
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
                { "id": "a", "type": "clip", "media": "film", "in": 50, "duration": 100, "mute": true, "link": "l" },
                { "id": "b", "type": "clip", "media": "film", "in": 200, "duration": 60, "mute": true }] },
            { "id": "sound", "kind": "audio", "name": "Audio", "items": [
                { "id": "a-sound", "type": "audio", "media": "film", "in": 50, "start": 0, "duration": 100, "link": "l" }] },
            { "id": "music", "kind": "audio", "name": "Music", "items": [
                { "id": "song-1", "type": "audio", "media": "song", "in": 0, "start": 0, "duration": 160 }] },
        ],
    });
    Desk::new(Arc::new(Project::from_value(project).unwrap()))
}

fn ids(ids: &[&str]) -> Vec<Id> {
    ids.iter().map(|id| (*id).to_owned()).collect()
}

fn ops(plan: &Plan) -> Value {
    plan.ops.iter().map(JsonField::to_value).collect()
}

fn after(desk: &Desk, plan: &Plan) -> Desk {
    Desk::new(desk.draft(&plan.ops).unwrap())
}

fn start_of(desk: &Desk, item: &str) -> f64 {
    desk.find(item).unwrap().start
}

#[test]
fn a_dragged_edge_sticks_to_the_nearest_target() {
    let desk = desk();
    let targets = desk.snap_targets(0.0, &HashSet::from(["title".to_owned()]), None);
    let snap = Snap {
        targets,
        threshold: 6.0,
    };
    let moved = desk.move_item("title", "text", 57.0, Some(&snap)).unwrap();
    assert_eq!((moved.start, moved.snap_at), (60.0, Some(60.0)));
    assert_eq!(start_of(&after(&desk, &moved.plan), "title"), 60.0);

    let free = desk.move_item("title", "text", 57.4, None).unwrap();
    assert_eq!((free.start, free.snap_at), (57.0, None));
}

#[test]
fn beats_of_the_music_are_targets() {
    let desk = desk();
    let beats = BeatMap::from([("song".to_owned(), vec![0.5, 1.5])]);
    let beats = Beats {
        by_media: &beats,
        pixels_per_frame: 4.0,
    };
    let playhead = desk.snap_playhead(44.0, Some(&beats), 2.0);
    assert_eq!((playhead.frame, playhead.snap_at), (45.0, Some(45.0)));
}

#[test]
fn a_clip_dropped_past_the_middle_of_the_next_changes_places_with_it() {
    let desk = desk();
    let moved = desk.move_item("a", "main", 120.0, None).unwrap();
    assert_eq!(moved.index, Some(1));
    let after = after(&desk, &moved.plan);
    let order: Vec<_> = after
        .project()
        .main_track()
        .unwrap()
        .items
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(order, ["b", "a"]);
    assert_eq!(start_of(&after, "a"), start_of(&after, "a-sound"));
}

#[test]
fn a_trimmed_clip_takes_its_sound_and_what_lies_over_the_footage_along() {
    let desk = desk();
    let trimmed = desk.trim("a", Edge::End, -30.0, None).unwrap();
    assert_eq!(trimmed.duration, 70.0);
    let after = after(&desk, &desk.with_overlays(trimmed.plan));
    assert_eq!(after.find("a-sound").unwrap().item.duration, 70.0);
    assert_eq!(
        (start_of(&after, "title"), start_of(&after, "cover")),
        (80.0, 20.0)
    );
}

#[test]
fn an_edge_stops_at_the_end_of_the_media() {
    let trimmed = desk().trim("a", Edge::Start, -80.0, None).unwrap();
    assert_eq!(trimmed.duration, 150.0);
    assert_eq!(
        ops(&trimmed.plan),
        json!([{ "op": "trim_item", "item": "a", "edge": "start", "frames": -50 }])
    );
}

#[test]
fn a_group_keeps_its_distances_and_stops_at_the_start() {
    let desk = desk();
    let lanes = ids(&["text", "over", "main", "sound", "music"]);
    let drag = Drag {
        frames: -50.0,
        lanes_down: 0,
        lanes: &lanes,
    };
    let moved = desk
        .move_group(&ids(&["title", "cover"]), &drag, None)
        .unwrap();
    assert_eq!(moved.shift, -20.0);
    let after = after(&desk, &moved.plan);
    assert_eq!(
        (start_of(&after, "title"), start_of(&after, "cover")),
        (90.0, 0.0)
    );
}

#[test]
fn a_deleted_main_clip_leaves_a_gap_until_it_is_closed() {
    let desk = desk();
    let left = after(&desk, &desk.delete(&ids(&["a"])).unwrap());
    assert_eq!(start_of(&left, "b"), 100.0);
    let closed = after(&left, &left.close_gap("main", "b").unwrap());
    assert_eq!(start_of(&closed, "b"), 0.0);
    let at_once = after(&desk, &desk.delete_closing_up(&ids(&["a"])).unwrap());
    assert_eq!(start_of(&at_once, "b"), 0.0);
}

#[test]
fn a_pasted_pair_is_linked_to_itself() {
    let desk = desk();
    let copied = desk.copy(&ids(&["a", "a-sound"]));
    let pasted = desk.paste(&copied, 160.0).unwrap();
    let after = after(&desk, &pasted.plan);
    let link = |item: &str| after.find(item).unwrap().item.link.clone();
    assert_eq!(link(&pasted.items[0]), link(&pasted.items[1]));
    assert_ne!(link(&pasted.items[0]), link("a"));
}

#[test]
fn files_dropped_behind_the_last_clip_follow_each_other() {
    let desk = desk();
    let project = desk.project();
    let film = &*project.media[0];
    let at = PlaceAt {
        track: Some("main"),
        ..PlaceAt::frame(500.0)
    };
    let placed = place_media(project, &[film, film], at, &mut taken_ids(project)).unwrap();
    let starts: Vec<_> = placed.placed.iter().map(|placed| placed.start).collect();
    assert_eq!(starts, [160.0, 760.0]);
    assert!(desk.draft(&placed.ops).is_ok());
}

#[test]
fn a_layer_that_would_be_empty_goes() {
    let desk = desk();
    let moved = desk.move_layer("cover", LayerStep::Forward).unwrap();
    let after = after(&desk, &moved.plan);
    assert!(after.track("over").is_none());
    assert!(desk.move_layer("title", LayerStep::Forward).is_err());
}

#[test]
fn a_ramp_plays_the_same_part_of_the_media() {
    let desk = desk();
    let retimed = desk.set_ramp("b", Ramp::Preset("montage")).unwrap();
    let after = after(&desk, &retimed.plan);
    let item = after.find("b").unwrap().item;
    assert_eq!(item.duration, retimed.duration);
    assert!((item.source_span() - 60.0).abs() < 2.0);
    assert!(desk.set_ramp("a", Ramp::Preset("montage")).is_err());
}

#[test]
fn the_preview_names_what_moves_and_what_goes() {
    let desk = desk();
    let preview = desk
        .preview(&desk.delete_closing_up(&ids(&["a"])).unwrap().ops)
        .unwrap();
    assert_eq!(preview.gone, ids(&["a", "a-sound"]));
    let places: Vec<_> = preview
        .places
        .iter()
        .map(|place| (place.item.as_str(), place.start))
        .collect();
    assert_eq!(places, [("b", 0.0)]);
}
