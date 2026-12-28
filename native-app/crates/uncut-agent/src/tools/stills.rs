//! Pictures of a storyboard's beats: frames of the edit as it is, or moments of a graphic that isn't
//! placed yet.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::number::round;
use uncut_model::{Frame, JsonField, Project, Track};
use uncut_protocol::agent::StoryboardBeat;
use uncut_store::new_file_in_project;

use super::Call;
use super::arguments::count;
use super::frames::{last_frame, size_of};
use crate::hosts::{Edit, FrameRenderer, FramesAsked, Picture};
use crate::js::{head, patterns};

const MOST: usize = 4;
const WIDTH: f64 = 480.0;

patterns! {
    GRAPHIC = r"^graphics\/[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.js$";
}

enum Moment {
    Frame(i64),
    Graphic { src: String, seconds: f64 },
}

/// Draws what the beats ask for and gives them its names. What didn't work is told.
pub(super) async fn add(call: &Call, beats: &mut [StoryboardBeat]) -> Vec<String> {
    let asked = call.arguments.get("beats").and_then(Value::as_array);
    let asked = asked.into_iter().flatten().enumerate();
    let asked = asked.filter_map(|(place, beat)| Some((place, moment(beat.get("still")?)?)));
    let mut asked: Vec<_> = asked.filter(|(place, _)| *place < beats.len()).collect();
    if asked.is_empty() {
        return Vec::new();
    }
    let Some(host) = call.caller.hosts().frames.clone() else {
        return vec!["This build of Uncut can't draw stills.".to_string()];
    };
    let mut notes = Vec::new();
    if asked.len() > MOST {
        notes.push(format!("Only the first {MOST} stills were drawn."));
        asked.truncate(MOST);
    }
    let round = call.caller.storyboards().await + 1;
    for (number, (place, moment)) in asked.into_iter().enumerate() {
        let name = format!("{}-s{round}-{number}.jpg", call.caller.turn());
        match draw(call, &*host, &moment).await {
            Ok(picture) => match keep(call, &name, picture).await {
                Ok(()) => beats[place].still = Some(name),
                Err(why) => notes.push(why),
            },
            Err(why) => notes.push(format!(
                "Beat {} has no still: {}.",
                place + 1,
                head(&why, 200)
            )),
        }
    }
    notes
}

fn moment(still: &Value) -> Option<Moment> {
    if let Some(frame) = count(still) {
        return Some(Moment::Frame(frame));
    }
    let name = still["graphic"].as_str()?;
    let src = match name.starts_with("graphics/") {
        true => name.to_string(),
        false => format!("graphics/{name}"),
    };
    let seconds = still["t"].as_f64().unwrap_or_default().max(0.0);
    GRAPHIC
        .is_match(&src)
        .then_some(Moment::Graphic { src, seconds })
}

async fn draw(call: &Call, host: &dyn FrameRenderer, moment: &Moment) -> Result<Picture, String> {
    let mut edit = Edit::of(&call.view);
    let canvas = &call.view.project.canvas;
    let width = canvas.width.min(WIDTH);
    let frame = match moment {
        Moment::Frame(frame) => (*frame).min(last_frame(&call.view.project)) as Frame,
        Moment::Graphic { src, seconds } => {
            let frame = round(seconds * canvas.fps);
            edit.project = Arc::new(alone(&call.view.project, src, frame + canvas.fps)?);
            frame
        }
    };
    let broken = host.rehearse(edit.clone(), None).await;
    if let Some(broken) = broken.map_err(|refusal| refusal.message)? {
        return Err(broken.why);
    }
    let drawn = host.draw(FramesAsked {
        edit,
        frames: vec![frame],
        size: size_of(canvas, width),
        sheet: None,
        is_look: true,
        is_run: false,
        is_blurred: false,
    });
    let mut drawn = drawn.await.map_err(|refusal| refusal.message)?;
    let left_out = drawn.read.iter().flat_map(|read| &read.left_out).next();
    if let Some(why) = left_out {
        return Err(why.clone());
    }
    drawn.pictures.pop().ok_or("nothing was drawn".to_string())
}

/// The project with nothing on its timeline but one graphic.
fn alone(project: &Project, src: &str, duration: Frame) -> Result<Project, String> {
    let track = json!({ "id": "still", "kind": "video", "name": "Still", "role": "main", "items": [
        { "id": "still-graphic", "type": "graphic", "src": src, "duration": duration },
    ] });
    let track = Track::from_value(track).map_err(|error| error.to_string())?;
    Ok(Project {
        tracks: vec![Arc::new(track)],
        ..project.clone()
    })
}

pub(super) async fn keep(call: &Call, name: &str, picture: Picture) -> Result<(), String> {
    let folder = call.caller.chat_folder().to_path_buf();
    let place = format!(".cache/agent-images/{name}");
    let written =
        tokio::task::spawn_blocking(move || new_file_in_project(&folder, place, &picture.bytes));
    match written.await {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(error)) => Err(format!("A still couldn't be saved: {error}.")),
        Err(_) => Err("A still couldn't be saved.".to_string()),
    }
}
