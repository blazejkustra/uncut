//! A project with graphics, and scripts whose pictures can be read as numbers.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use tempfile::TempDir;
use uncut_core::Timeline;
use uncut_engine::test_support::{SIZE, Shelf};
use uncut_media::test_support::media_set;
use uncut_model::{JsonField, Project};

/// Shows the frame of its own time, and what the props add to it, as the test media do.
pub const NUMBER: &str = "
    import { rect } from 'uncut';
    export const props = { more: 0 };
    export const cells = (number, width) =>
        Array.from({ length: 16 }, (_, k) => rect({
            id: `cell-${k}`, x: k * width / 16, y: 0, w: width / 16, h: 40,
            fill: (number >> k) & 1 ? '#fff' : '#000',
        }));
    export default (t, { frame, width, props }) => cells(frame + props.more, width);
";

/// A library with the media set, and a folder for scripts.
pub struct Studio {
    pub shelf: Arc<Shelf>,
    folder: TempDir,
}

impl Studio {
    pub fn new() -> Self {
        let shelf = Shelf::of_the_media_set();
        for name in ["still.png", "clear.png"] {
            shelf.put_file(name, media_set().join(name));
        }
        let folder = tempfile::tempdir().expect("a folder");
        fs::create_dir(folder.path().join("graphics")).expect("graphics/");
        shelf.put_graphics(folder.path().join("graphics"));
        let studio = Self { shelf, folder };
        studio.write("number.js", NUMBER);
        studio
    }

    pub fn write(&self, name: &str, script: &str) {
        fs::write(self.graphics().join(name), script).expect("a script");
    }

    pub fn graphics(&self) -> PathBuf {
        self.folder.path().join("graphics")
    }
}

/// A graphic of a track over the film. `more` adds fields or replaces them.
pub fn graphic(id: &str, script: &str, start: u32, duration: u32, more: Value) -> Value {
    let mut item = json!({
        "id": id, "type": "graphic", "src": format!("graphics/{script}"),
        "start": start, "duration": duration,
    });
    let fields = item.as_object_mut().expect("an object");
    fields.extend(more.as_object().cloned().unwrap_or_default());
    item
}

/// 30 frames a second, as large as the test media, with one track for each of `over`.
pub fn project(clips: &[Value], over: &[Value]) -> Arc<Project> {
    let media = |id: &str, kind: &str, frames: u32| {
        json!({
            "id": id, "kind": kind, "name": id, "path": id,
            "probe": { "frames": frames, "width": SIZE.0, "height": SIZE.1 },
        })
    };
    let mut tracks: Vec<_> = over
        .iter()
        .enumerate()
        .map(|(place, item)| {
            json!({
                "id": format!("over-{place}"), "kind": "video", "name": "Over", "items": [item],
            })
        })
        .collect();
    tracks.push(json!({
        "id": "main", "kind": "video", "role": "main", "name": "Main", "items": clips,
    }));
    let project = json!({
        "format": "uncut/0",
        "name": "Graphics",
        "canvas": { "width": SIZE.0, "height": SIZE.1, "fps": 30 },
        "media": [
            media("h264-bframes.mp4", "video", 240),
            media("h264-one-gop.mp4", "video", 240),
            media("still.png", "image", 1),
            media("clear.png", "image", 1),
        ],
        "tracks": tracks,
    });
    Arc::new(Project::from_value(project).expect("a project"))
}

pub fn timeline(clips: &[Value], over: &[Value]) -> Arc<Timeline> {
    Arc::new(Timeline::new(&project(clips, over)))
}
