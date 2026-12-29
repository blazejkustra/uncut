//! Timelines of other editors that go into a project. How they are read and written is compared with
//! the TypeScript app by the judge (family interchange).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::interchange::{
    KnownMedia, SettledImport, SourceFile, TimelineFile, TimelineFormat, TimelineSource,
    WrittenTimeline, read_fcpxml, settle_import, write_timeline,
};
use uncut_core::plan::Desk;
use uncut_model::{JsonField, MediaKind, Op, Project};

fn empty() -> Project {
    let project = json!({
        "format": "uncut/0", "name": "Film", "textLooks": 1,
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [],
        "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] }],
    });
    Project::from_value(project).unwrap()
}

fn known(id: &str, kind: MediaKind, has_sound: bool, frames: Option<f64>) -> KnownMedia {
    KnownMedia {
        id: id.to_owned(),
        kind,
        has_sound,
        frames,
    }
}

fn added(media: &KnownMedia) -> Op {
    let mut probe = json!({ "hasAudio": media.has_sound });
    if let Some(frames) = media.frames {
        probe["frames"] = json!(frames);
    }
    let media = json!({
        "id": media.id, "kind": media.kind.to_string(), "name": media.id,
        "path": format!("/x/{}", media.id), "probe": probe,
    });
    Op::from_value(json!({ "op": "add_media", "media": media })).unwrap()
}

/// The project the import makes, held to its rules.
fn built(media: &HashMap<String, KnownMedia>, settled: &SettledImport) -> Arc<Project> {
    let canvas = settled
        .canvas
        .iter()
        .map(|canvas| json!({ "op": "update_project", "set": { "canvas": canvas.to_value() } }));
    let canvas = canvas.map(|op| Op::from_value(op).unwrap());
    let ops = canvas.chain(media.values().map(added));
    let ops: Vec<Op> = ops.chain(settled.ops.iter().cloned()).collect();
    let project = Desk::new(Arc::new(empty())).draft(&ops);
    project.unwrap_or_else(|problem| panic!("{problem}: {:#?}", settled.ops))
}

fn settled(file: &TimelineFile, media: &HashMap<String, KnownMedia>) -> SettledImport {
    settle_import(&empty(), file, media, &mut HashSet::new()).unwrap()
}

#[test]
fn whatever_a_file_says_becomes_an_edit_that_a_project_takes() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../judge/cases/interchange");
    let cases = fs::read_to_string(cases.join("random.jsonl")).unwrap();
    let cases = cases
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap());
    let mut clips = 0;
    for case in cases.filter(|case| case["fn"] == "interchange.read") {
        let Ok(file) = read_fcpxml(case["input"]["text"].as_str().unwrap()) else {
            continue;
        };
        for turn in 0..6 {
            let mut media = HashMap::new();
            for clip in &file.clips {
                let TimelineSource::File(path) = &clip.plays else {
                    continue;
                };
                let count = media.len();
                let id = format!("m{count}");
                let kind = match (count + turn) % 6 {
                    0 => known(&id, MediaKind::Video, true, Some(120.0)),
                    1 => known(&id, MediaKind::Video, false, Some(2000.0)),
                    2 => known(&id, MediaKind::Audio, true, Some(500.0)),
                    3 => known(&id, MediaKind::Image, false, None),
                    4 => known(&id, MediaKind::Video, true, None),
                    _ => continue,
                };
                media.entry(path.clone()).or_insert(kind);
            }
            let project = built(&media, &settled(&file, &media));
            clips += project
                .tracks
                .iter()
                .map(|track| track.items.len())
                .sum::<usize>();
        }
    }
    assert!(clips > 500, "{clips} clips");
}

#[test]
fn a_detached_sound_and_a_clip_past_the_end_of_its_file_keep_their_places() {
    let file = r#"<fcpxml><resources><format id="r1" frameDuration="1/30s" width="1920" height="1080"/>
<asset id="a" src="file:///x/talk.mov"/><asset id="s" src="file:///x/song.wav"/></resources>
<sequence format="r1"><spine>
<asset-clip ref="a" name="Talk" offset="0s" start="1s" duration="2s">
<asset-clip ref="a" name="Voice" lane="-1" offset="1s" start="1s" duration="2s"/>
<asset-clip ref="s" name="Song" lane="1" offset="2s" duration="1s"/>
</asset-clip>
<asset-clip ref="a" name="Long" offset="2s" start="3s" duration="5s"/>
</spine></sequence></fcpxml>"#;
    let file = read_fcpxml(file).unwrap();
    let media = HashMap::from([
        (
            "/x/talk.mov".to_owned(),
            known("talk", MediaKind::Video, true, Some(150.0)),
        ),
        (
            "/x/song.wav".to_owned(),
            known("song", MediaKind::Audio, true, Some(900.0)),
        ),
    ]);
    let settled = settled(&file, &media);
    assert_eq!(
        settled.warnings,
        ["Long is 90 frames shorter: its file ends there."]
    );
    let project = built(&media, &settled);
    let clips = project.tracks.iter().flat_map(|track| {
        let of = track.kind.to_string();
        let items = track.items.iter();
        items.map(move |item| {
            let start = item.start.unwrap_or_default();
            (of.clone(), item.name.clone().unwrap(), start, item.duration)
        })
    });
    let clip =
        |kind: &str, name: &str, start, length| (kind.to_owned(), name.to_owned(), start, length);
    assert_eq!(
        clips.collect::<Vec<_>>(),
        [
            clip("video", "Talk", 0.0, 60.0),
            clip("video", "Long", 0.0, 60.0),
            clip("audio", "Voice", 0.0, 60.0),
            clip("audio", "Song", 30.0, 30.0),
        ]
    );
}

fn film(items: &Value, sounds: &Value) -> Project {
    let mut project = empty().to_value();
    project["media"] = json!([{
        "id": "talk", "kind": "video", "name": "talk.mov", "path": "/x/talk.mov",
        "probe": { "frames": 300, "fps": 60, "width": 3840, "height": 2160, "hasAudio": true },
    }]);
    project["tracks"][0]["items"] = items.clone();
    let sounds = json!({ "id": "a", "kind": "audio", "name": "Voice", "items": sounds });
    project["tracks"].as_array_mut().unwrap().push(sounds);
    Project::from_value(project).unwrap()
}

fn written(project: &Project, format: TimelineFormat) -> WrittenTimeline {
    write_timeline(project, format, |media| SourceFile {
        channels: 1,
        rate: 44_100,
        ..SourceFile::new(media.path.clone())
    })
}

#[test]
fn a_detached_sound_and_even_speeds_go_out_and_come_back() {
    let slow = json!({
        "id": "s", "type": "clip", "name": "Slow", "media": "talk", "in": 61, "duration": 80,
        "speed": 0.7, "mute": true, "link": "l",
    });
    let mut voice = slow.clone();
    voice["id"] = json!("v");
    voice["type"] = json!("audio");
    voice["start"] = json!(0);
    voice["mute"] = json!(false);
    let fast = json!({
        "id": "f", "type": "clip", "name": "Fast", "media": "talk", "in": 0, "duration": 50, "speed": 4,
    });
    let project = film(&json!([slow, fast]), &json!([voice]));
    let file = written(&project, TimelineFormat::Fcpxml);
    assert_eq!(file.warnings, [""; 0]);
    assert!(
        file.text
            .contains(r#"frameDuration="100/6000s" width="3840" height="2160""#)
    );
    assert!(file.text.contains(r#"audioChannels="1" audioRate="44100""#));
    assert_eq!(file.text.matches(r#"srcEnable="video""#).count(), 1);
    assert_eq!(file.text.matches(r#"srcEnable="audio""#).count(), 1);

    let read = read_fcpxml(&file.text).unwrap();
    let talk = known("talk", MediaKind::Video, true, Some(300.0));
    let media = HashMap::from([("/x/talk.mov".to_owned(), talk)]);
    let settled = settled(&read, &media);
    assert_eq!(settled.warnings, [""; 0]);
    let back = built(&media, &settled);
    let items = back.tracks.iter().flat_map(|track| &track.items);
    let items: Vec<_> = items
        .map(|item| {
            let is_muted = item.mute == Some(true);
            (item.in_frame, item.duration, item.speed, is_muted)
        })
        .collect();
    assert_eq!(
        items,
        [
            (Some(61.0), 80.0, Some(0.7), true),
            (Some(0.0), 50.0, Some(4.0), false),
            (Some(61.0), 80.0, Some(0.7), false),
        ]
    );
}

/// The media frames that a clip of a written file plays at frames after its start.
fn played(clip: &str, frames: &[f64]) -> Vec<f64> {
    let value = |text: &str, key: &str| -> f64 {
        let (_, after) = text.split_once(&format!("{key}=\"")).unwrap();
        let time = after.split('"').next().unwrap().trim_end_matches('s');
        let (part, whole) = time.split_once('/').unwrap_or((time, "1"));
        part.parse::<f64>().unwrap() / whole.parse::<f64>().unwrap() * 30.0
    };
    let start = value(clip, " start");
    let points: Vec<_> = clip
        .split("<timept")
        .skip(1)
        .map(|point| (value(point, " time"), value(point, " value")))
        .collect();
    let at = |frame: &f64| {
        let time = start + frame;
        let after = points.partition_point(|(at, _)| *at <= time);
        let (from, to) = (
            points[after - 1],
            points.get(after).unwrap_or(&points[after - 1]),
        );
        let share = (time - from.0) / (to.0 - from.0).max(1e-9);
        (from.1 + (to.1 - from.1) * share).round()
    };
    frames.iter().map(at).collect()
}

#[test]
fn ramps_reversed_held_and_looped_clips_play_the_frames_they_play_here() {
    let project = film(
        &json!([
            { "id": "a", "type": "clip", "name": "Back", "media": "talk", "in": 20, "duration": 60, "reverse": true },
            { "id": "b", "type": "clip", "name": "Held", "media": "talk", "in": 270, "duration": 60, "hold": true },
            { "id": "c", "type": "clip", "name": "Ramp", "media": "talk", "in": 30, "duration": 60,
              "speedKeys": [{ "frame": 0, "speed": 1 }, { "frame": 40, "speed": 3 }] },
            { "id": "d", "type": "clip", "name": "Round", "media": "talk", "in": 280, "duration": 60, "loop": true },
        ]),
        &json!([]),
    );
    let file = written(&project, TimelineFormat::Fcpxml);
    assert_eq!(file.warnings, ["Round plays once: its loop is left out."]);
    let clips: Vec<_> = file.text.split("<asset-clip").skip(1).collect();
    assert_eq!(played(clips[0], &[0.0, 30.0, 60.0]), [280.0, 250.0, 220.0]);
    assert_eq!(played(clips[1], &[0.0, 20.0, 40.0]), [270.0, 290.0, 299.0]);
    let ramp = &project.tracks[0].items[2];
    let here = [0.0, 13.0, 40.0, 60.0].map(|frame| (30.0 + ramp.source_frames(frame)).round());
    assert_eq!(played(clips[2], &[0.0, 13.0, 40.0, 60.0]), here);
    assert!(clips[3].contains(r#"duration="4000/6000s""#));
    assert!(!clips[2].contains("srcEnable"));

    let list = written(&project, TimelineFormat::Edl).text;
    assert!(list.contains("00:00:07:10 00:00:09:10 00:00:00:00 00:00:02:00\nM2   AX       -030.0"));
    assert!(list.contains("004  AX       AA/V  C        00:00:09:10 00:00:10:00 00:00:06:00"));
}

#[test]
fn what_a_file_leaves_out_is_said_once_for_each_kind() {
    let clip = |id: &str, kind: &str, start: f64| {
        json!({
            "id": id, "type": kind, "name": id, "media": "talk", "in": 0, "duration": 50,
            "start": start, "link": "l", "animation": { "in": { "module": "move.pop", "duration": 5 } },
        })
    };
    let words = |id: &str, start: f64| json!({ "id": id, "type": "captions", "source": "talk", "start": start, "duration": 20 });
    let picture = clip("Picture", "clip", 0.0);
    let captions = json!([words("one", 0.0), words("two", 30.0)]);
    let cut_together = film(&json!([picture]), &json!([clip("Voice", "audio", 0.0)]));
    let mut late = film(&json!([picture]), &json!([clip("Voice", "audio", 10.0)])).to_value();
    late["tracks"].as_array_mut().unwrap().push(json!({
        "id": "t", "kind": "text", "name": "Captions", "items": captions,
    }));
    let late = Project::from_value(late).unwrap();

    let animation = "Picture's animation is left out.";
    assert_eq!(
        written(&cut_together, TimelineFormat::Edl).warnings,
        [animation]
    );
    assert_eq!(
        written(&late, TimelineFormat::Edl).warnings,
        [
            animation,
            "Voice isn't in the EDL: only sound that is cut with the main track is.",
            "Track Captions isn't in the EDL: an EDL has one picture track.",
        ]
    );
    assert_eq!(
        written(&late, TimelineFormat::Fcpxml).warnings,
        [
            "The animations of 2 items are left out.",
            "2 items are left out: only clips, sounds and plain text carry over.",
        ]
    );
}
