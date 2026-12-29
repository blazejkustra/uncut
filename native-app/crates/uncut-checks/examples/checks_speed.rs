//! How long every check takes together on a large project.

use std::collections::HashSet;
use std::time::Instant;

use serde_json::{Value, json};
use uncut_checks::{
    BrandPalette, Evidence, GraphicFonts, PluginRule, Request, RuleSet, RuleSpec, Severity,
    SoundProfile, run,
};
use uncut_model::{Id, JsonField, Project};

const ROUNDS: usize = 40;
const FPS: usize = 30;

struct Studio {
    speech: HashSet<Id>,
    brand: BrandPalette,
}

impl Evidence for Studio {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        Some(&self.speech)
    }

    fn brand(&self) -> Option<Option<&BrandPalette>> {
        Some(Some(&self.brand))
    }

    fn has_font(&self, family: &str) -> Option<bool> {
        Some(family == "Inter")
    }

    fn graphic_fonts(&self, _src: &str) -> Option<GraphicFonts> {
        Some(GraphicFonts::default())
    }
}

/// 500 clips of three cameras, 600 texts on three tracks, 300 graphics, 100 pieces of music and
/// 500 sound effects.
fn large_project() -> Project {
    let clips = (0..500).map(|index| {
        json!({
            "id": format!("clip-{index}"), "type": "clip", "media": format!("cam-{}", index % 3), "duration": 60,
            "speed": 1 + index % 2, "transform": { "x": index % 7, "y": 0, "w": 1080, "h": 1350, "fit": "cover" },
        })
    });
    let titles = (0..3).map(|track| {
        let items = (0..200).map(|index| {
            json!({
                "id": format!("text-{track}-{index}"), "type": "text", "start": index * 150 + track * 20, "duration": 130,
                "text": "Fix the **login** · bug seamlessly. In [[seconds]] * minutes.",
                "style": { "font": if track == 0 { "Inter" } else { "Lost" }, "color": "#123456", "size": 25 },
                "animation": { "in": { "module": "move.rise", "duration": 8 } },
            })
        });
        track_of(&format!("titles-{track}"), "text", "Titles", items.collect())
    });
    let graphics = (0..300).map(|index| {
        json!({
            "id": format!("graphic-{index}"), "type": "graphic", "src": format!("graphics/{}.html", index % 40),
            "start": index * 100, "duration": 80,
        })
    });
    let music = (0..100).map(|index| {
        json!({ "id": format!("song-{index}"), "type": "audio", "media": "song", "start": index * 300, "duration": 300 })
    });
    let effects = (0..500).map(|index| {
        json!({
            "id": format!("effect-{index}"), "type": "audio", "media": format!("effect-{}", index % 50),
            "start": index * 60 + 13, "duration": 20,
        })
    });
    let mut tracks: Vec<_> = titles.collect();
    tracks.push(track_of("over", "video", "Video 2", graphics.collect()));
    let mut main = track_of("main", "video", "Main", clips.collect());
    main["role"] = "main".into();
    tracks.push(main);
    tracks.push(track_of("music", "audio", "Music", music.collect()));
    tracks.push(track_of("effects", "audio", "SFX", effects.collect()));
    let project = json!({
        "format": "uncut/0",
        "name": "Large",
        "canvas": { "width": 1080, "height": 1350, "fps": FPS },
        "media": media(),
        "tracks": tracks,
    });
    Project::from_value(project).expect("a project")
}

fn track_of(id: &str, kind: &str, name: &str, items: Vec<Value>) -> Value {
    json!({ "id": id, "kind": kind, "name": name, "items": items })
}

fn media() -> Vec<Value> {
    let probe =
        json!({ "frames": 100_000, "fps": 30, "width": 1920, "height": 1080, "hasAudio": true });
    let cameras = (0..3).map(|index| {
        json!({
            "id": format!("cam-{index}"), "kind": "video", "name": format!("Camera {index}"),
            "path": format!("media/cam-{index}.mp4"), "probe": probe,
        })
    });
    let effects = (0..50).map(|index| {
        json!({
            "id": format!("effect-{index}"), "kind": "audio", "name": format!("click {index}"),
            "path": format!("media/click-{index}.wav"),
        })
    });
    let song =
        json!({ "id": "song", "kind": "audio", "name": "Lofi 75 BPM", "path": "media/song.mp3" });
    cameras.chain(effects).chain([song]).collect()
}

fn main() {
    let project = large_project();
    let items: usize = project.tracks.iter().map(|track| track.items.len()).sum();
    let studio = Studio {
        speech: HashSet::from(["cam-0".to_owned()]),
        brand: BrandPalette {
            kit: "Acme".to_owned(),
            colours: vec!["#ffffff".to_owned()],
        },
    };
    let plugins = [PluginRule {
        id: "acme.words".to_owned(),
        title: "Few words".to_owned(),
        description: String::new(),
        severity: Severity::Info,
        hint: None,
        plugin: "Acme".to_owned(),
        spec: RuleSpec::MaxWords(8.0),
    }];
    for sound in SoundProfile::ALL {
        let request = Request {
            rules: RuleSet::Agent,
            sound,
            plugins: &plugins,
            ..Request::default()
        };
        let mut times: Vec<_> = (0..ROUNDS)
            .map(|_| {
                let start = Instant::now();
                std::hint::black_box(run(&project, &studio, request));
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        let first = times[0];
        times.sort_by(f64::total_cmp);
        let found = run(&project, &studio, request).checks.len();
        println!(
            "{items} items, {} sounds: {found} findings, middle {:.2} ms, slowest {:.2} ms, first {first:.2} ms",
            sound.as_str(),
            times[ROUNDS / 2],
            times[ROUNDS - 1]
        );
    }
}
