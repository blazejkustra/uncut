//! The player's mix when the levels of a sound become known while it plays.

use std::process::Command;
use std::sync::Arc;

use serde_json::json;
use tempfile::TempDir;
use uncut_core::{Envelope, Timeline};
use uncut_engine::test_support::{Clicks, News, Shelf, Speaker, wait_until};
use uncut_engine::{Platform, Player, Program};
use uncut_media::test_support::tools;
use uncut_model::{JsonField, Project};

/// Ten seconds of music that goes 12 dB down under a voice as long.
fn music_under_a_voice() -> Arc<Timeline> {
    let media = |id: &str| json!({ "id": id, "kind": "audio", "name": id, "path": id });
    let duck = json!({ "module": "audio.duck", "params": { "under": ["voice"], "amountDb": -12 } });
    let track = |id: &str, effects: serde_json::Value| {
        json!({
            "id": id, "kind": "audio", "name": id, "mixer": { "effects": effects },
            "items": [{
                "id": format!("in-{id}"), "type": "audio", "media": id,
                "in": 0, "start": 0, "duration": 300,
            }],
        })
    };
    let project = json!({
        "format": "uncut/0", "name": "Film",
        "canvas": { "width": 640, "height": 360, "fps": 30 },
        "media": [media("voice"), media("music")],
        "tracks": [track("voice", json!([])), track("music", json!([duck]))],
    });
    let project = Project::from_value(project).expect("a project");
    Arc::new(Timeline::new(&Arc::new(project)))
}

fn speech_after_a_pause() -> Envelope {
    let mut levels = vec![-70.0; 150];
    levels.resize(1000, -20.0);
    Envelope::new(100.0, levels)
}

fn put_tone(shelf: &Shelf, folder: &TempDir, media: &str) {
    let file = folder.path().join(format!("{media}.wav"));
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-threads", "2", "-f", "lavfi"]);
    ffmpeg.args(["-i", "sine=frequency=220:duration=10"]);
    assert!(ffmpeg.arg(&file).status().unwrap().success());
    shelf.put_file(media, file);
}

#[test]
fn music_goes_down_once_the_levels_of_the_voice_are_known() {
    let folder = TempDir::new().unwrap();
    let shelf = Arc::new(Shelf::default());
    for media in ["voice", "music"] {
        put_tone(&shelf, &folder, media);
    }
    let platform = Platform {
        sound: Some(Speaker::maker(0.01, &Clicks::default())),
        ..Platform::portable(tools()).expect("a GPU")
    };
    let news = News::default();
    let player = Player::start(platform, Arc::clone(&shelf) as _, news.teller());
    let player = player.expect("a player");
    let peak = || {
        let (_, tracks) = player.meters();
        tracks.get("music").map_or(0.0, |level| level.peak[0])
    };
    player.show(Program::Timeline(music_under_a_voice()));
    player.play(1.0);
    wait_until("at its volume", || peak() > 0.12);
    shelf.put_levels("voice", speech_after_a_pause());
    player.levels_changed();
    wait_until("down", || (0.01..0.035).contains(&peak()));
    assert!(player.position().frame < 250.0);
    assert_eq!(player.position().rate, 1.0);
}
