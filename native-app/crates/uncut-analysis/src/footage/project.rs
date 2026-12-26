use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use uncut_compat::json;
use uncut_core::Origin;
use uncut_model::{Media, MediaKind, Project};

use crate::queue::{Target, TargetKind};

const USUAL_FPS: f64 = 30.0;

/// The media of a project that searches can find. The sounds of the library aren't among them.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectFootage {
    pub folder: PathBuf,
    pub name: String,
    pub clips: Vec<ProjectClip>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectClip {
    pub name: String,
    pub target: Target,
}

impl ProjectFootage {
    pub fn of(folder: &Path, project: &Project) -> Self {
        let fps = project.canvas.fps;
        let media = project.media.iter();
        let clips = media.filter(|media| Origin::of_media(media).is_some());
        Self {
            folder: folder.to_path_buf(),
            name: project.name.trim().to_owned(),
            clips: clips.map(|media| clip_of(folder, media, fps)).collect(),
        }
    }

    /// Reads a project that isn't open. What isn't understood is left out.
    pub fn read(folder: &Path, name: &str) -> Option<Self> {
        let text = fs::read_to_string(folder.join("project.json")).ok()?;
        Some(Self::of_document(&json::parse(&text).ok()?, folder, name))
    }

    fn of_document(document: &Value, folder: &Path, name: &str) -> Self {
        let own_name = document["name"].as_str().map(str::trim);
        let fps = document["canvas"]["fps"].as_f64().filter(|fps| *fps > 0.0);
        let fps = fps.unwrap_or(USUAL_FPS);
        let media = document["media"].as_array().into_iter().flatten();
        Self {
            folder: folder.to_path_buf(),
            name: own_name
                .filter(|name| !name.is_empty())
                .unwrap_or(name)
                .to_owned(),
            clips: media
                .filter_map(|media| clip_in(folder, media, fps))
                .collect(),
        }
    }
}

fn clip_of(folder: &Path, media: &Media, fps: f64) -> ProjectClip {
    let probe = media.probe.as_ref();
    let frames = probe.and_then(|probe| probe.frames);
    ProjectClip {
        name: media.name.clone(),
        target: Target {
            project: folder.to_path_buf(),
            media: media.id.clone(),
            path: folder.join(&media.path),
            kind: match media.kind {
                MediaKind::Video => TargetKind::Video,
                MediaKind::Audio => TargetKind::Audio,
                MediaKind::Image => TargetKind::Image,
            },
            has_sound: probe.and_then(|probe| probe.has_audio),
            seconds: frames.map(|frames| frames / fps),
        },
    }
}

fn clip_in(folder: &Path, media: &Value, fps: f64) -> Option<ProjectClip> {
    let source = &media["source"];
    let module = source["module"].as_str().unwrap_or_default();
    Origin::of(module, source["origin"].as_str())?;
    let kind = match media["kind"].as_str()? {
        "video" => TargetKind::Video,
        "audio" => TargetKind::Audio,
        "image" => TargetKind::Image,
        _ => return None,
    };
    let path = media["path"].as_str()?;
    let probe = &media["probe"];
    Some(ProjectClip {
        name: media["name"].as_str().unwrap_or(path).to_owned(),
        target: Target {
            project: folder.to_path_buf(),
            media: media["id"].as_str()?.to_owned(),
            path: folder.join(path),
            kind,
            has_sound: probe["hasAudio"].as_bool(),
            seconds: probe["frames"].as_f64().map(|frames| frames / fps),
        },
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_sounds_of_the_library_arent_footage_and_the_document_names_the_project() {
        let document = json!({
            "name": " My film ",
            "canvas": { "fps": 25 },
            "media": [
                { "id": "a", "kind": "video", "path": "a.mp4", "name": "a", "probe": { "frames": 50 } },
                { "id": "b", "kind": "audio", "path": "b.m4a", "name": "b", "source": { "module": "library.sfx" } },
                { "id": "c", "kind": "smell", "path": "c" },
                { "kind": "video", "path": "d" },
                7,
            ],
        });
        let footage = ProjectFootage::of_document(&document, Path::new("/p"), "fallback");
        assert_eq!(footage.name, "My film");
        assert_eq!(footage.clips.len(), 1);
        let target = &footage.clips[0].target;
        assert_eq!(target.path, Path::new("/p/a.mp4"));
        assert_eq!(target.seconds, Some(2.0));
        let unnamed = ProjectFootage::of_document(&json!([]), Path::new("/p"), "fallback");
        assert_eq!(
            (unnamed.name.as_str(), unnamed.clips.len()),
            ("fallback", 0)
        );
    }
}
