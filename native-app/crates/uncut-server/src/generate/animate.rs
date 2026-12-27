//! Animations: a scene script of Claude's or of an agent's, drawn frame by frame into a video.

use std::fs;
use std::io;

use serde_json::{Value, json};
use uncut_compat::trouble;
use uncut_media::Cancel;
use uncut_plugins::generators::{Film, Status};

use crate::exports::{Drawer, Movie};

const FPS: u32 = 30;
const SCRIPT: &str = "graphics/animation.js";
/// In percent.
const TELL_EVERY: u32 = 5;
const RULES: &str = "\
You draw one short animation for a video editor and answer with one scene script only: no \
explanation, no other files. It is a JavaScript file as described below, with a default export \
that draws every moment of the asked length. Paint a full-size background: the video isn't \
transparent. Use no media of the project and no files. Move things with springs and easing, and \
let the last second rest on the finished picture.";

/// Stops the drawing when nobody waits for it any more.
struct Waiting(Cancel);

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

pub(super) fn rules() -> String {
    format!("{RULES}\n\n{}", uncut_agent::tools::graphics_guide())
}

pub(super) fn question(film: &Film) -> String {
    let (width, height) = film.size;
    format!(
        "An animation, {width}x{height} pixels, {} seconds at {FPS} frames a second.\n\
         What to draw: {}",
        film.seconds, film.prompt
    )
}

/// The same question after a script that can't be drawn.
pub(super) fn question_again(film: &Film, script: &str, problem: &str) -> String {
    format!(
        "{}\n\nThis script can't be drawn: {problem}\nAnswer with the whole script, corrected.\n\n\
         ```js\n{script}\n```",
        question(film)
    )
}

/// Writes the video to the film's place.
pub(super) async fn draw(
    drawer: &Drawer,
    film: &Film,
    script: &str,
    status: &Status,
) -> Result<(), String> {
    let cancel = Cancel::default();
    let _waiting = Waiting(cancel.clone());
    let (drawer, script, status) = (drawer.clone(), script.to_string(), status.clone());
    let (output, size, project) = (film.out.clone(), film.size, project(film));
    let drawing = tokio::task::spawn_blocking(move || {
        let folder = with_script(&script);
        let folder = folder.map_err(|error| {
            format!(
                "The animation couldn't be drawn: {}.",
                trouble::reason(&error)
            )
        })?;
        let movie = Movie {
            folder: folder.path().to_path_buf(),
            project,
            output,
            size,
        };
        let mut told = 0;
        drawer.draw(movie, &cancel, |share| {
            let percent = (share * 100.0) as u32;
            if percent >= told + TELL_EVERY {
                told = percent;
                status(&format!("Drawing it, {percent} %"));
            }
        })
    });
    drawing
        .await
        .map_err(|_| "Drawing it stopped after an error of its own.".to_owned())?
}

fn with_script(script: &str) -> io::Result<tempfile::TempDir> {
    let folder = tempfile::Builder::new()
        .prefix("uncut-animation-")
        .tempdir()?;
    fs::create_dir(folder.path().join("graphics"))?;
    fs::write(folder.path().join(SCRIPT), script)?;
    Ok(folder)
}

/// Nothing but the animation, over the whole canvas.
fn project(film: &Film) -> Value {
    let (width, height) = film.size;
    let frames = (film.seconds * f64::from(FPS)).round().max(1.0);
    let item = json!({
        "id": "animation", "type": "graphic", "src": SCRIPT, "start": 0, "duration": frames,
    });
    json!({
        "format": "uncut/0",
        "name": "Animation",
        "canvas": { "width": width, "height": height, "fps": FPS, "background": "#000000" },
        "media": [],
        "tracks": [{ "id": "picture", "kind": "video", "name": "Picture", "items": [item] }],
    })
}
