//! The projects the mock knows.

use std::sync::Arc;

use jiff::{Timestamp, ToSpan as _};
use serde_json::{Value, json};
use uncut_model::{JsonField as _, Project};
use uncut_protocol::RecentProject;

pub const HOME: &str = "/Users/you";
const FPS: f64 = 30.0;

/// What a new window shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Start {
    #[default]
    Welcome,
    Film,
    Large,
    Empty,
    /// The welcome screen of a Mac without projects.
    New,
}

impl Start {
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "welcome" => Some(Self::Welcome),
            "film" => Some(Self::Film),
            "large" => Some(Self::Large),
            "empty" => Some(Self::Empty),
            "new" => Some(Self::New),
            _ => None,
        }
    }
}

struct Known {
    folder: &'static str,
    name: &'static str,
    seconds: f64,
    scene: &'static str,
    hours_ago: f64,
}

const KNOWN: [Known; 5] = [
    Known {
        folder: "Croatia, day four.uncut",
        name: "Croatia, day four",
        seconds: 21.0,
        scene: "lighthouse",
        hours_ago: 0.2,
    },
    Known {
        folder: "Road trip teaser.uncut",
        name: "Road trip teaser",
        seconds: 34.0,
        scene: "coast-road",
        hours_ago: 26.0,
    },
    Known {
        folder: "Release notes video.uncut",
        name: "Release notes video",
        seconds: 72.0,
        scene: "talk",
        hours_ago: 75.0,
    },
    Known {
        folder: "Drone tests.uncut",
        name: "Drone tests",
        seconds: 185.0,
        scene: "shoreline",
        hours_ago: 200.0,
    },
    Known {
        folder: "Night harbour.uncut",
        name: "Night harbour",
        seconds: 48.0,
        scene: "blue-hour",
        hours_ago: 420.0,
    },
];

const FILM: &str = "/Users/you/Movies/Croatia, day four.uncut";
const LARGE: &str = "/Users/you/Movies/Two thousand items.uncut";
const EMPTY: &str = "/Users/you/Movies/Untitled.uncut";

/// Media, name and length in seconds. The first six are the film's shots.
const MEDIA: [(&str, &str, f64); 8] = [
    ("coast-road", "The coast road", 46.0),
    ("sun-bay", "Sun over the bay", 137.0),
    ("shoreline", "Shoreline from above", 58.0),
    ("lighthouse", "The lighthouse", 27.0),
    ("sunset", "Sunset at sea", 55.0),
    ("blue-hour", "Blue hour", 62.0),
    ("talk", "Morning talk", 248.0),
    ("road-second", "Road, second pass", 39.0),
];
const MUSIC: (&str, &str, f64) = ("evening-theme", "Evening theme", 96.0);
const SHOTS: usize = 6;
const SHOT: f64 = 105.0;
const LONG_SHOT: f64 = 360.0;

pub fn seconds_of(media: &str) -> Option<f64> {
    let all = MEDIA.iter().chain(std::iter::once(&MUSIC));
    all.into_iter()
        .find(|(id, _, _)| *id == media)
        .map(|(_, _, seconds)| *seconds)
}

pub fn first(start: Start) -> Option<&'static str> {
    match start {
        Start::Welcome | Start::New => None,
        Start::Film => Some(FILM),
        Start::Large => Some(LARGE),
        Start::Empty => Some(EMPTY),
    }
}

fn dir_of(known: &Known) -> String {
    format!("{HOME}/Movies/{}", known.folder)
}

/// The folder of the project that was open last.
pub fn last() -> String {
    dir_of(&KNOWN[0])
}

pub fn recents() -> Vec<RecentProject> {
    let now = Timestamp::now();
    let project = |known: &Known| RecentProject {
        dir: dir_of(known),
        name: known.name.to_string(),
        opened_at: now
            .saturating_sub(((known.hours_ago * 60.0) as i64).minutes())
            .map_or(String::new(), |time| time.to_string()),
        missing: false,
    };
    KNOWN.iter().map(project).collect()
}

pub fn card(dir: &str) -> Option<(f64, &'static str)> {
    let known = KNOWN.iter().find(|known| dir_of(known) == dir)?;
    Some((known.seconds, known.scene))
}

pub fn open(dir: &str) -> Option<Arc<Project>> {
    if dir == EMPTY {
        return empty("Untitled", 1920.0, 1080.0, 30.0);
    }
    let project = match dir {
        LARGE => large(),
        _ => {
            let known = KNOWN.iter().find(|known| dir_of(known) == dir)?;
            film(known.name, SHOT)
        }
    };
    Project::from_value(project).ok().map(Arc::new)
}

pub fn empty(name: &str, width: f64, height: f64, fps: f64) -> Option<Arc<Project>> {
    let project = json!({
        "format": "uncut/0", "name": name,
        "canvas": { "width": width, "height": height, "fps": fps },
        "media": [],
        "tracks": [
            { "id": "titles", "kind": "text", "name": "Titles", "items": [] },
            { "id": "main", "kind": "video", "name": "Footage", "role": "main", "items": [] },
            { "id": "voice", "kind": "audio", "name": "Voice", "items": [] },
            { "id": "music", "kind": "audio", "name": "Music", "items": [] },
        ],
    });
    Project::from_value(project).ok().map(Arc::new)
}

fn media() -> Value {
    let video = |(id, name, seconds): &(&str, &str, f64)| {
        json!({
            "id": id, "kind": "video", "name": name, "path": format!("media/{id}.mov"),
            "probe": { "frames": seconds * FPS, "fps": FPS, "width": 3840, "height": 2160,
                       "hasAudio": true },
        })
    };
    let (id, name, seconds) = MUSIC;
    let music = json!({
        "id": id, "kind": "audio", "name": name, "path": "media/evening-theme.wav",
        "probe": { "frames": seconds * FPS, "hasAudio": true },
    });
    MEDIA.iter().map(video).chain([music]).collect()
}

/// The film before it was cut down: 1:12 long.
pub fn long_cut(name: &str) -> Option<Arc<Project>> {
    Project::from_value(film(name, LONG_SHOT))
        .ok()
        .map(Arc::new)
}

fn film(name: &str, length: f64) -> Value {
    let ins = [300.0, 1750.0, 700.0, 240.0, 1040.0, 60.0];
    let shots = MEDIA.iter().take(SHOTS).zip(ins).enumerate();
    let pictures = shots.clone().map(|(index, ((id, _, _), from))| {
        let mut shot = json!({
            "id": format!("shot-{}", index + 1), "type": "clip", "media": id, "in": from,
            "duration": length, "mute": true, "link": format!("link-{}", index + 1),
        });
        if matches!(index, 2 | 4) {
            shot["transitionIn"] = json!({ "module": "transition.crossfade", "duration": 18 });
        }
        shot
    });
    let voices = shots.map(|(index, ((id, _, _), from))| {
        json!({
            "id": format!("voice-{}", index + 1), "type": "audio", "media": id, "in": from,
            "start": index as f64 * length, "duration": length, "link": format!("link-{}", index + 1),
        })
    });
    let title = |id: &str, text: &str, start: f64, duration: f64| json!({ "id": id, "type": "text", "text": text, "start": start, "duration": duration });
    json!({
        "format": "uncut/0", "name": name,
        "canvas": { "width": 1920, "height": 1080, "fps": FPS },
        "media": media(),
        "tracks": [
            { "id": "titles", "kind": "text", "name": "Titles", "items": [
                title("title-1", "Day four", 0.0, 99.0),
                title("title-2", "Golden hour on the coast", 120.0, 84.0),
                title("title-3", "The lighthouse at dusk", 330.0, 84.0),
                title("title-4", "Blue hour, Zadar", 537.0, 84.0),
            ]},
            { "id": "main", "kind": "video", "name": "Footage", "role": "main",
              "items": pictures.collect::<Vec<_>>() },
            { "id": "voice", "kind": "audio", "name": "Voice",
              "items": voices.collect::<Vec<_>>() },
            { "id": "music", "kind": "audio", "name": "Music", "items": [
                { "id": "music-1", "type": "audio", "media": "evening-theme", "in": 0, "start": 0,
                  "duration": length * SHOTS as f64, "gainDb": -6, "fadeIn": 36, "fadeOut": 60 },
            ]},
        ],
    })
}

/// 2,000 items on 12 tracks: three with pictures, three with text, six with sound.
fn large() -> Value {
    let lanes = [
        ("text", 3, 200),
        ("video", 3, 200),
        ("audio", 5, 150),
        ("audio", 1, 50),
    ];
    let mut tracks = Vec::new();
    for (kind, count, items) in lanes {
        for _ in 0..count {
            tracks.push(lane(kind, tracks.len(), items));
        }
    }
    let main = tracks.iter().position(|track| track["name"] == "Video 6");
    if let Some(main) = main {
        tracks[main]["role"] = json!("main");
    }
    json!({
        "format": "uncut/0", "name": "Two thousand items",
        "canvas": { "width": 1920, "height": 1080, "fps": FPS },
        "media": media(), "tracks": tracks,
    })
}

const LARGE_END: usize = 36_000;

fn lane(kind: &str, number: usize, count: usize) -> Value {
    let step = LARGE_END / count;
    let is_main = kind == "video" && number == 5;
    let item = |index: usize| {
        let id = format!("{kind}-{number}-{index}");
        let duration = step - if is_main { 0 } else { step / 9 };
        let (media, _, seconds) = MEDIA[(index + number) % MEDIA.len()];
        let room = (seconds * FPS) as usize - duration;
        let mut item = match kind {
            "text" => json!({ "type": "text", "text": format!("Title {}", index + 1) }),
            "video" => json!({ "type": "clip", "media": media, "in": index * 37 % room }),
            _ => json!({ "type": "audio", "media": media, "in": index * 53 % room }),
        };
        item["id"] = json!(id);
        item["duration"] = json!(duration);
        match kind {
            "audio" => item["gainKeys"] = volume_keys(duration),
            _ => item["keys"] = opacity_keys(duration),
        }
        if !is_main {
            item["start"] = json!(index * step);
        }
        item
    };
    let name = match kind {
        "text" => format!("Text {}", number + 1),
        "video" => format!("Video {}", number + 1),
        _ => format!("Voice {}", number + 1),
    };
    json!({
        "id": format!("lane-{number}"), "kind": kind, "name": name,
        "items": (0..count).map(item).collect::<Vec<_>>(),
    })
}

fn opacity_keys(duration: usize) -> Value {
    json!([
        { "frame": 0, "opacity": 0.2, "scale": 1, "ease": "inOut" },
        { "frame": duration / 3, "opacity": 1, "scale": 1.2, "ease": "out" },
        { "frame": duration - 10, "opacity": 0.4, "scale": 1 },
    ])
}

fn volume_keys(duration: usize) -> Value {
    json!([
        { "frame": duration / 4, "db": -4 },
        { "frame": duration / 2, "db": 2 },
        { "frame": duration - 8, "db": -9 },
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_large_project_has_two_thousand_items_on_twelve_tracks() {
        let project = open(LARGE).unwrap();
        let items: usize = project.tracks.iter().map(|track| track.items.len()).sum();
        assert_eq!((project.tracks.len(), items), (12, 2000));
    }

    #[test]
    fn every_known_project_opens() {
        for project in recents() {
            assert!(open(&project.dir).is_some(), "{}", project.dir);
        }
    }
}
