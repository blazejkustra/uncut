//! Timeline files of other editors among the imported files: the files their clips play come in
//! too, and the timeline is built in the same edit.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

use serde_json::{Value, json};
use uncut_core::interchange::{
    KnownMedia, NOT_EMPTY, TimelineClip, TimelineFile, TimelineFormat, TimelineSource, canvas_of,
    check_lanes, read_fcpxml, settle_import,
};
use uncut_media::MediaKind;
use uncut_media::probe::{AUDIO_EXTENSIONS, check_path, is_image_path, is_media_path};
use uncut_model::{Canvas, Id, JsonField, Media, MediaProbe, Op, Project, UpdateMedia};
use uncut_protocol::ImportedTimeline;

use super::Request;
use super::job::{File, Left, real};
use super::names::media_id;
use crate::paths::name_of;

const MOST_MEGABYTES: u64 = 10;
/// What is said about one timeline.
const MOST_SENTENCES: usize = 30;
const NOT_MEDIA: &str = "It isn't a video, a sound or a picture, so its clips are left out.";
const OUT_OF_REACH: &str = "It isn't in the timeline's own folder, so its clips are left out. \
                            Name it in the same import to bring it in.";
const NOT_THERE: &str = "The file doesn't exist. Its clips stay on the timeline, without a picture \
                         or sound, until it is back.";

pub(super) struct Timeline {
    pub file: File,
    read: TimelineFile,
    /// The files its clips play, by the paths it gives.
    plays: HashMap<String, PathBuf>,
    /// Those that aren't there.
    missing: Vec<String>,
}

/// What puts a timeline into the project.
pub(super) struct Built {
    pub timeline: ImportedTimeline,
    placeholders: Vec<Media>,
    ops: Vec<Op>,
}

impl Built {
    /// `canvas` is the one the project gets with it.
    pub fn ops(&self, project: &Project, canvas: Option<&Canvas>) -> Vec<Value> {
        let fps = canvas.unwrap_or(&project.canvas).fps;
        let retimed = retimed(project, fps).into_iter();
        let placeholders = self.placeholders.iter();
        let placeholders =
            placeholders.map(|media| json!({ "op": "add_media", "media": media.to_value() }));
        let ops = self.ops.iter().map(JsonField::to_value);
        let retimed = retimed.map(|op| op.to_value());
        retimed.chain(placeholders).chain(ops).collect()
    }
}

pub(super) fn has_room(project: &Project) -> bool {
    let is_empty = project.tracks.iter().all(|track| track.items.is_empty());
    is_empty && project.main_track().is_some()
}

fn is_timeline(path: &str) -> bool {
    TimelineFormat::of_name(path) == Some(TimelineFormat::Fcpxml)
}

/// Takes the timeline file out of the imported files, and puts the files that its clips play
/// there. A project holds one timeline, so the first that can be read is taken.
pub(super) fn take(
    files: Vec<File>,
    request: &Request,
    left: &mut Left,
) -> (Option<Timeline>, Vec<File>) {
    let (timelines, mut files): (Vec<_>, Vec<_>) =
        files.into_iter().partition(|file| is_timeline(&file.path));
    let given: HashSet<_> = files.iter().map(|file| file.real.clone()).collect();
    let project = request.turn.is_some().then_some(&request.opening.folder);
    let mut taken: Option<Timeline> = None;
    for file in timelines {
        let read = match taken {
            Some(_) => Err(NOT_EMPTY.to_owned()),
            None => read_file(Path::new(&file.path)),
        };
        match read {
            Ok(read) => {
                let reach = project.map(|project| Reach {
                    beside: file.real.parent().map(Path::to_path_buf),
                    media: real(project).join("media"),
                    given: &given,
                });
                taken = Some(Timeline::new(file, read, reach.as_ref(), left));
            }
            Err(problem) => left.fail(file.at, &file.path, problem),
        }
    }
    if let Some(timeline) = &taken {
        files.extend(timeline.files(given));
    }
    (taken, files)
}

fn read_file(path: &Path) -> Result<TimelineFile, String> {
    let name = name_of(path);
    let unreadable = |_| format!("{name} couldn't be read.");
    let size = fs::metadata(path).map_err(unreadable)?.len();
    if size > MOST_MEGABYTES * 1024 * 1024 {
        return Err(format!(
            "{name} is too big for a timeline file (over {MOST_MEGABYTES} MB)."
        ));
    }
    let bytes = fs::read(path).map_err(unreadable)?;
    let read = read_fcpxml(&String::from_utf8_lossy(&bytes))?;
    check_lanes(&read)?;
    Ok(read)
}

fn path_of(clip: &TimelineClip) -> Option<&String> {
    match &clip.plays {
        TimelineSource::File(path) => Some(path),
        TimelineSource::Title(_) => None,
    }
}

/// What a timeline may play that an agent imports. The files it names were never asked about.
struct Reach<'a> {
    beside: Option<PathBuf>,
    /// The footage in the project's folder.
    media: PathBuf,
    given: &'a HashSet<PathBuf>,
}

impl Reach<'_> {
    fn has(&self, path: &Path) -> bool {
        let file = real(path);
        let climbs = file.components().any(|part| part == Component::ParentDir);
        let is_beside = file.parent().map(real) == self.beside;
        !climbs && (is_beside || file.starts_with(&self.media)) || self.given.contains(&file)
    }
}

impl Timeline {
    fn new(file: File, read: TimelineFile, reach: Option<&Reach>, left: &mut Left) -> Self {
        let mut timeline = Self {
            file,
            read,
            plays: HashMap::new(),
            missing: Vec::new(),
        };
        let mut seen = HashSet::new();
        let paths = timeline.read.clips.iter().filter_map(path_of);
        for path in paths.filter(|path| seen.insert(path.as_str())) {
            let at = Path::new(path);
            let problem = match check_path(at) {
                _ if !is_media_path(at) => NOT_MEDIA,
                _ if reach.is_some_and(|reach| !reach.has(at)) => OUT_OF_REACH,
                Ok(()) => {
                    timeline.plays.insert(path.clone(), real(at));
                    continue;
                }
                Err(_) if at.is_absolute() && is_gone(at) => {
                    timeline.plays.insert(path.clone(), at.to_path_buf());
                    timeline.missing.push(path.clone());
                    NOT_THERE
                }
                Err(problem) => problem,
            };
            left.fail(timeline.file.at, path, problem);
        }
        timeline
    }

    /// The files that are there, each once, without those that were given by themselves.
    fn files(&self, mut given: HashSet<PathBuf>) -> Vec<File> {
        let mut there: Vec<_> = self.plays.iter().collect();
        there.retain(|(path, _)| !self.missing.contains(path));
        there.sort();
        there.retain(|(_, real)| given.insert(PathBuf::clone(real)));
        let files = there.into_iter().map(|(path, real)| File {
            at: self.file.at,
            path: path.clone(),
            real: real.clone(),
            is_of_timeline: true,
        });
        files.collect()
    }

    pub fn canvas(&self, project: &Project) -> Option<Canvas> {
        canvas_of(project, &self.read)
    }

    /// `known`: the media of the project and those that come in with the timeline, by where their
    /// files are, with the lengths at the rate of the timeline.
    pub fn build(
        &self,
        project: &Project,
        known: &HashMap<PathBuf, Media>,
        taken: &mut HashSet<Id>,
        left: &mut Left,
    ) -> Option<Built> {
        let mut placeholders = Vec::new();
        let mut media = HashMap::new();
        let mut paths: Vec<_> = self.plays.iter().collect();
        paths.sort();
        for (path, real) in paths {
            let is_missing = self.missing.contains(path);
            let entry = match known.get(real) {
                Some(entry) => known_media(entry, is_missing),
                None if is_missing => {
                    let entry = placeholder(path, taken);
                    let known = known_media(&entry, true);
                    placeholders.push(entry);
                    known
                }
                None => continue,
            };
            media.insert(path.clone(), entry);
        }
        let (at, path) = (self.file.at, &self.file.path);
        match settle_import(project, &self.read, &media, taken) {
            Ok(settled) => {
                say(settled.warnings, |sentence| left.fail(at, path, sentence));
                let is_clip = |op: &&Op| matches!(op, Op::InsertItem(_));
                Some(Built {
                    timeline: ImportedTimeline {
                        path: path.clone(),
                        clips: settled.ops.iter().filter(is_clip).count(),
                    },
                    placeholders,
                    ops: settled.ops,
                })
            }
            Err(problem) => {
                left.fail(at, path, problem);
                None
            }
        }
    }
}

fn say(mut sentences: Vec<String>, mut tell: impl FnMut(String)) {
    let more = sentences.len().saturating_sub(MOST_SENTENCES);
    sentences.truncate(MOST_SENTENCES);
    sentences.into_iter().for_each(&mut tell);
    if more > 0 {
        tell(format!("{more} more things in it didn't carry over."));
    }
}

fn is_gone(path: &Path) -> bool {
    let error = fs::metadata(path).err();
    error.is_some_and(|error| error.kind() == ErrorKind::NotFound)
}

fn known_media(media: &Media, is_missing: bool) -> KnownMedia {
    let probe = media.probe.as_ref();
    let has_sound = probe.and_then(|probe| probe.has_audio);
    KnownMedia {
        id: media.id.clone(),
        kind: media.kind,
        has_sound: is_missing || media.kind == MediaKind::Audio || has_sound == Some(true),
        frames: probe.and_then(|probe| probe.frames),
    }
}

/// A file that isn't there, as far as its name tells. A video may have sound, so that its clips
/// under the main track are heard when it is back.
fn placeholder(path: &str, taken: &mut HashSet<Id>) -> Media {
    let file = Path::new(path);
    let name = name_of(file);
    let extension = file.extension().unwrap_or_default().to_string_lossy();
    let is_sound = AUDIO_EXTENSIONS.contains(&extension.to_lowercase().as_str());
    let kind = match () {
        () if is_image_path(file) => MediaKind::Image,
        () if is_sound => MediaKind::Audio,
        () => MediaKind::Video,
    };
    let mut media = Media::new(media_id(&name, taken), kind, name, path.to_owned());
    if kind != MediaKind::Image {
        let mut probe = MediaProbe::new();
        probe.has_audio = Some(true);
        media.probe = Some(probe);
    }
    media
}

/// The media of a project as it counts their lengths at another rate.
pub(super) fn at_rate(media: &Media, from: f64, to: f64) -> Media {
    let mut media = media.clone();
    if let Some(probe) = &mut media.probe {
        let frames = probe.frames.filter(|_| from != to);
        if let Some(frames) = frames {
            probe.frames = Some((frames * to / from).floor().max(1.0));
        }
    }
    media
}

/// The edits that put these lengths into the project.
fn retimed(project: &Project, fps: f64) -> Vec<Op> {
    let media = project.media.iter().filter_map(|media| {
        let retimed = at_rate(media, project.canvas.fps, fps);
        let probe = retimed
            .probe
            .filter(|probe| media.probe.as_ref() != Some(probe))?;
        let set = json!({ "probe": probe.to_value() });
        let set = set.as_object().cloned().unwrap_or_default();
        Some(UpdateMedia::new(media.id.clone(), set).into())
    });
    media.collect()
}
