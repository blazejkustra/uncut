use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha1::{Digest, Sha1};
use uncut_compat::{json, number};
use uncut_core::Origin;
use uncut_media::{MediaKind, Poster, find_poster};
use uncut_protocol::{FootageKind, MediaOfProject, MediaOrigin, RecentMedia};
use uncut_store::iso;

use crate::paths::{name_of, plain};
use crate::whole_files::copy_new;

const USUAL_FPS: f64 = 30.0;
const LONGEST_ID: usize = 200;

/// A media as the index keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    #[serde(flatten)]
    pub media: RecentMedia,
    /// With the name, this tells copies of one file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<f64>,
}

/// A project whose media are listed.
#[derive(Clone, Debug)]
pub struct Listed {
    pub folder: PathBuf,
    pub name: String,
}

impl Entry {
    /// The media of a project whose files are there. Their posters are copied to `pictures`.
    pub fn all_of(project: &Listed, pictures: &Path) -> Vec<Self> {
        let text = fs::read_to_string(project.folder.join("project.json"));
        let document = text.ok().and_then(|text| json::parse(&text).ok());
        let Some(document) = document else {
            return Vec::new();
        };
        let fps = document["canvas"]["fps"].as_f64().filter(|fps| *fps > 0.0);
        let fps = fps.unwrap_or(USUAL_FPS);
        let project = Listed {
            folder: project.folder.clone(),
            name: text_in(&document["name"]).unwrap_or_else(|| project.name.clone()),
        };
        let media = document["media"].as_array().into_iter().flatten();
        let entries = media.filter_map(|media| Self::of(media, &project, fps, pictures));
        entries.collect()
    }

    fn of(media: &Value, project: &Listed, fps: f64, pictures: &Path) -> Option<Self> {
        let (stored, id) = (text_in(&media["path"])?, text_in(&media["id"])?);
        let kind: FootageKind = serde_json::from_value(media["kind"].clone()).ok()?;
        let source = &media["source"];
        let module = source["module"].as_str().unwrap_or_default();
        let origin = Origin::of(module, source["origin"].as_str())?;
        let path = plain(&project.folder.join(&stored));
        let file = fs::metadata(&path).ok().filter(Metadata::is_file)?;
        let probe = &media["probe"];
        let seconds = probe["frames"].as_f64().filter(|frames| *frames != 0.0);
        let seconds = seconds.map(|frames| number::parse(&number::to_fixed(frames / fps, 2)));
        let either =
            |one: &str, other: &str| text_in(&source[one]).or_else(|| text_in(&source[other]));
        let created = either("recordedAt", "createdAt").or_else(|| text_in(&source["at"]));
        let entry = id_of(&path);
        let poster = Poster {
            project: &project.folder,
            media_id: &id,
            path: &project.folder.join(&stored),
            kind: kind_of(kind),
            seconds: None,
            colour: None,
        };
        let has_picture = has_picture(&entry, &poster, pictures);
        Some(Self {
            media: RecentMedia {
                name: text_in(&media["name"]).unwrap_or_else(|| name_of(&path)),
                kind,
                origin: shown_origin(origin),
                seconds,
                width: probe["width"].as_f64(),
                height: probe["height"].as_f64(),
                project: MediaOfProject {
                    dir: project.folder.display().to_string(),
                    name: project.name.clone(),
                },
                device: either("device", "deviceName"),
                app: either("bundleId", "app"),
                created: created.unwrap_or_else(|| made_at(&file)),
                thumb: has_picture.then_some(true),
                copies: path.starts_with(&project.folder).then_some(true),
                path: path.display().to_string(),
                id: entry,
            },
            bytes: Some(file.len() as f64),
        })
    }

    /// When it was made, in milliseconds. What isn't a time is before all others.
    pub fn time(&self) -> i64 {
        time_of(&self.media.created).unwrap_or(i64::MIN)
    }
}

/// The name of a path in the index.
pub fn id_of(path: &Path) -> String {
    let hash = Sha1::digest(path.as_os_str().as_encoded_bytes());
    let digits = hash.iter().take(8).map(|byte| format!("{byte:02x}"));
    digits.collect()
}

/// Copied once, so that it stays when the project goes.
fn has_picture(entry: &str, poster: &Poster, pictures: &Path) -> bool {
    let name = format!("{entry}.jpg");
    if pictures.join(&name).exists() {
        return true;
    }
    let is_plain = !poster.media_id.contains('/') && poster.media_id.len() <= LONGEST_ID;
    let made = is_plain.then(|| find_poster(poster)).flatten();
    made.is_some_and(|made| {
        let copied = fs::create_dir_all(pictures).and_then(|()| copy_new(&made, pictures, &name));
        copied.is_ok()
    })
}

fn text_in(value: &Value) -> Option<String> {
    let text = uncut_compat::text::trim(value.as_str()?);
    (!text.is_empty()).then(|| text.to_owned())
}

fn made_at(file: &Metadata) -> String {
    let made = file.created().or_else(|_| file.modified());
    let made = made.unwrap_or(SystemTime::UNIX_EPOCH);
    let since = made.duration_since(UNIX_EPOCH).unwrap_or_default();
    iso(i64::try_from(since.as_millis()).unwrap_or_default())
}

fn time_of(text: &str) -> Option<i64> {
    if let Ok(time) = text.parse::<jiff::Timestamp>() {
        return Some(time.as_millisecond());
    }
    let is_day = text.len() == "2026-01-01".len();
    let time = text.parse::<jiff::civil::DateTime>().ok()?;
    let zone = if is_day {
        jiff::tz::TimeZone::UTC
    } else {
        jiff::tz::TimeZone::system()
    };
    Some(zone.to_timestamp(time).ok()?.as_millisecond())
}

fn kind_of(kind: FootageKind) -> MediaKind {
    match kind {
        FootageKind::Video => MediaKind::Video,
        FootageKind::Image => MediaKind::Image,
        FootageKind::Audio => MediaKind::Audio,
    }
}

fn shown_origin(origin: Origin) -> MediaOrigin {
    match origin {
        Origin::Capture => MediaOrigin::Capture,
        Origin::Import => MediaOrigin::Import,
        Origin::Generated => MediaOrigin::Generated,
    }
}
