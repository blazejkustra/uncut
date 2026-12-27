//! Films of a single clip, to see a file or a clip alone as the export would draw it.

use std::path::Path;
use std::sync::Arc;

use uncut_agent::hosts::Edit;
use uncut_model::{Canvas, Item, ItemType, Media, MediaKind, ModuleUse, Project, Track, TrackKind};

/// Longer than any file, in frames.
const ENDLESS: f64 = 1e9;
/// What changes the colours of a clip and nothing else.
const COLOURS: [&str; 3] = ["effect.color", "effect.invert", "effect.look"];

/// A media over the whole canvas. Of its frames, `fps` make a second of the file.
pub fn film_of(folder: &Path, media: Arc<Media>, size: (u32, u32), fps: f64) -> Edit {
    with_effects(folder, media, size, fps, Vec::new())
}

pub fn with_effects(
    folder: &Path,
    media: Arc<Media>,
    size: (u32, u32),
    fps: f64,
    effects: Vec<ModuleUse>,
) -> Edit {
    let mut canvas = Canvas::new(size.0.into(), size.1.into(), fps);
    canvas.background = Some("#000000".to_owned());
    let mut clip = Item::new("clip".to_owned(), ItemType::Clip, ENDLESS);
    clip.media = Some(media.id.clone());
    clip.in_frame = Some(0.0);
    clip.start = Some(0.0);
    clip.effects = Some(effects);
    let (id, name) = ("picture".to_owned(), "Picture".to_owned());
    let track = Track::new(id, TrackKind::Video, name, vec![Arc::new(clip)]);
    let project = Project::new(
        "uncut/0".to_owned(),
        "One clip".to_owned(),
        canvas,
        vec![media],
        vec![Arc::new(track)],
    );
    Edit {
        folder: folder.to_path_buf(),
        revision: 0,
        project: Arc::new(project),
    }
}

/// A file as a media that isn't in any project.
pub fn file_as_media(file: &Path, kind: MediaKind) -> Arc<Media> {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    let path = file.to_string_lossy();
    let media = Media::new(
        "file".to_owned(),
        kind,
        name.into_owned(),
        path.into_owned(),
    );
    Arc::new(media)
}

/// The clip with its own colours, without its place, its moves and its other effects.
pub fn colours_alone(edit: &Edit, item: &Item, media: &Arc<Media>, size: (u32, u32)) -> Edit {
    let effects = item.effects.iter().flatten();
    let effects = effects.filter(|effect| COLOURS.contains(&effect.module.as_str()));
    let effects = effects.cloned().collect();
    let fps = edit.project.canvas.fps;
    let alone = with_effects(&edit.folder, Arc::clone(media), size, fps, effects);
    let project = Project {
        luts: edit.project.luts.clone(),
        ..Project::clone(&alone.project)
    };
    Edit {
        project: Arc::new(project),
        ..alone
    }
}
