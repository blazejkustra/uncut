//! Timelines of other editors that go into a project. How they are read and written is compared with
//! the TypeScript app by the judge (family interchange).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::interchange::{
    KnownMedia, SettledImport, TimelineFile, TimelineSource, read_fcpxml, settle_import,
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
