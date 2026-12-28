use std::collections::HashSet;

use uncut_compat::number::{round, to_fixed};
use uncut_model::timeline::main_end;
use uncut_model::{
    AddMedia, Frame, Id, JsonField as _, Media, MediaKind, MediaProbe, Object, Op, TrackKind,
};

use super::background::Added;
use super::desk::Desk;
use super::fields::{Fields, NewTrack};
use super::pairs::{inserted_clips, with_sound_pairs};
use super::place::{IMAGE_SECONDS, MediaPart, PlaceAt, place_media};
use super::room::is_free;
use super::{Plan, Planned};
use crate::arrange::{taken_ids, unique_id};
use crate::source::known_length;

const MEDIA_GONE: &str = "That media isn't in the project any more.";
/// Less music than this before the end of the video isn't worth adding.
const LEAST_MUSIC_SECONDS: f64 = 3.0;
const LONGEST_ID: usize = 40;

/// How long what has no length of its own lasts on the timeline, in seconds, from the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DefaultLengths {
    pub still: f64,
    pub text: f64,
}

impl Default for DefaultLengths {
    fn default() -> Self {
        Self {
            still: IMAGE_SECONDS,
            text: 3.0,
        }
    }
}

impl DefaultLengths {
    pub fn still_frames(&self, fps: f64) -> Frame {
        round(self.still * fps).max(1.0)
    }

    pub fn text_frames(&self, fps: f64) -> Frame {
        round(self.text * fps).max(1.0)
    }
}

/// A sound that the library has put into the project's folder.
#[derive(Clone, Debug)]
pub struct LibrarySound {
    pub library_id: String,
    pub name: String,
    /// None when the project has it already.
    pub path: Option<String>,
    pub seconds: f64,
    /// Its credits.
    pub source: Option<Object>,
    /// Music ends with the video and fades. A sound effect plays whole.
    pub is_music: bool,
}

impl Desk {
    fn placeable(&self, media: &str) -> Result<&Media, String> {
        let media = self.media(media).ok_or(MEDIA_GONE)?;
        if media.kind != MediaKind::Image && known_length(media).is_none() {
            return Err(no_length(media));
        }
        Ok(media)
    }

    /// Adds a media from the library: a picture at the end of the main track, a sound at the
    /// playhead. A video brings its sound along on an audio track.
    pub fn add_media(
        &self,
        media: &str,
        playhead: Frame,
        part: Option<MediaPart>,
        lengths: DefaultLengths,
    ) -> Planned<Added> {
        let media = self.placeable(media)?;
        if media.kind == MediaKind::Audio {
            return self.drop_media(&media.id, playhead, None, part, lengths);
        }
        let main = self.project().main_track();
        let main = main.ok_or("This project has no main track.")?;
        if main.locked == Some(true) {
            return Err("The main track is locked. Unlock it to add clips.".to_owned());
        }
        let id = unique_id("clip", &mut taken_ids(self.project()));
        let part = match part.filter(|_| media.kind != MediaKind::Image) {
            Some(part) => part,
            None => MediaPart {
                from: 0.0,
                frames: self.whole_length(media, lengths),
            },
        };
        let clip = clip_fields(&id, media, part.from);
        let ops = vec![clip.number("duration", part.frames).insert_on(&main.id)];
        let summary = format!("Add {} to the timeline", media.name);
        Ok(self.added(ops, summary, id, main_end(self.project())))
    }

    fn whole_length(&self, media: &Media, lengths: DefaultLengths) -> Frame {
        let known = known_length(media).filter(|_| media.kind != MediaKind::Image);
        known.unwrap_or_else(|| lengths.still_frames(self.fps()))
    }

    fn added(&self, ops: Vec<Op>, summary: String, item: Id, start: Frame) -> Added {
        let clips = inserted_clips(&ops);
        Added {
            plan: Plan::new(with_sound_pairs(self.project(), ops, &clips), summary),
            item,
            start,
        }
    }

    /// Adds a media at the playhead over the main track, where nothing moves for it.
    pub fn add_at_playhead(
        &self,
        media: &str,
        playhead: Frame,
        lengths: DefaultLengths,
    ) -> Planned<Added> {
        let media = self.placeable(media)?;
        if media.kind == MediaKind::Audio {
            return self.drop_media(&media.id, playhead, None, None, lengths);
        }
        let start = playhead.floor().max(0.0);
        let duration = self.whole_length(media, lengths);
        let main = self.main_lane().unwrap_or(0);
        let mut above = self.project().tracks[..main].iter().rev();
        let free = above.find(|track| {
            track.kind == TrackKind::Video
                && track.locked != Some(true)
                && is_free(track, start, duration)
        });
        let mut taken = taken_ids(self.project());
        let mut ops = Vec::new();
        let track = free.map(|track| track.id.clone());
        let track = track.unwrap_or_else(|| {
            let new = NewTrack {
                id: unique_id("generated", &mut taken),
                kind: TrackKind::Video,
                name: "Generated".to_owned(),
            };
            ops.push(new.at(main));
            new.id
        });
        let id = unique_id("clip", &mut taken);
        let clip = clip_fields(&id, media, 0.0);
        let clip = clip.number("start", start).number("duration", duration);
        ops.push(clip.insert_on(&track));
        let summary = format!("Add {} at the playhead", media.name);
        Ok(self.added(ops, summary, id, start))
    }

    /// Adds a media dropped on the timeline: on the track under it when that takes it, else where
    /// `place_media` puts it.
    pub fn drop_media(
        &self,
        media: &str,
        frame: Frame,
        track: Option<&str>,
        part: Option<MediaPart>,
        lengths: DefaultLengths,
    ) -> Planned<Added> {
        let media = self.media(media).ok_or(MEDIA_GONE)?;
        let at = PlaceAt {
            frame,
            track,
            image_seconds: lengths.still,
            part,
        };
        let mut taken = taken_ids(self.project());
        let placement = place_media(self.project(), &[media], at, &mut taken)?;
        let placed = placement.placed.into_iter().next();
        let placed = placed.ok_or_else(|| no_length(media))?;
        let summary = format!("Add {} to the timeline", media.name);
        Ok(self.added(placement.ops, summary, placed.item, placed.start))
    }

    /// Adds a sound from the library at the playhead, with its media when that is new.
    pub fn add_library_sound(&self, sound: &LibrarySound, playhead: Frame) -> Planned<Added> {
        let fps = self.fps();
        let mut taken = taken_ids(self.project());
        let mut ops = Vec::new();
        let whole = (sound.seconds * fps).floor().max(1.0);
        let (media, frames) = match self.media_from_library(&sound.library_id) {
            Some(media) => {
                let probe = media.probe.as_ref();
                let frames = probe.and_then(|probe| probe.frames);
                (media.id.clone(), frames.unwrap_or(whole))
            }
            None => {
                let path = sound.path.as_ref().filter(|path| !path.is_empty());
                let path =
                    path.ok_or_else(|| format!("{} isn't in the project yet.", sound.name))?;
                let id = media_id(&sound.name, &taken);
                taken.insert(id.clone());
                ops.push(AddMedia::new(new_sound(sound, &id, path, whole)).into());
                (id, whole)
            }
        };
        let start = playhead.floor().max(0.0);
        let duration = self.library_length(sound, start, frames)?;
        let mut tracks = self.project().tracks.iter();
        let free = tracks.find(|track| {
            track.kind == TrackKind::Audio
                && !track.is_main()
                && track.locked != Some(true)
                && is_free(track, start, duration)
        });
        let track = free.map(|track| track.id.clone());
        let track = track.unwrap_or_else(|| {
            let (base, name) = if sound.is_music {
                ("music", "Music")
            } else {
                ("sfx", "Sound effects")
            };
            let new = NewTrack {
                id: unique_id(base, &mut taken),
                kind: TrackKind::Audio,
                name: name.to_owned(),
            };
            ops.push(new.last());
            new.id
        });
        let fade = |seconds: f64| f64::min(seconds * fps, (duration / 4.0).floor());
        let has_fades = sound.is_music && fade(1.0) > 0.0;
        let id = unique_id(if sound.is_music { "audio" } else { "sound" }, &mut taken);
        let item = Fields::new()
            .text("id", &id)
            .text("type", "audio")
            .text("media", &media)
            .number("in", 0.0)
            .number("duration", duration)
            .number("start", start)
            .when(has_fades, |fields| {
                fields
                    .number("fadeIn", fade(1.0))
                    .number("fadeOut", fade(2.0))
            });
        ops.push(item.insert_on(&track));
        let shelf = if sound.is_music { "music" } else { "sound" };
        let summary = format!("Add {} from the {shelf} library", sound.name);
        Ok(Added {
            plan: Plan::new(ops, summary),
            item: id,
            start,
        })
    }

    fn library_length(
        &self,
        sound: &LibrarySound,
        start: Frame,
        frames: Frame,
    ) -> Result<Frame, String> {
        let end = self.end();
        if !sound.is_music || end <= 0.0 {
            return Ok(frames);
        }
        let duration = f64::min(frames, end - start);
        if duration >= LEAST_MUSIC_SECONDS * self.fps() {
            return Ok(duration);
        }
        if start >= end {
            return Err("The playhead is at the end of the video. Move it to where the music should start, then add it.".to_owned());
        }
        let left = to_fixed((end - start) / self.fps(), 1);
        Err(format!(
            "Only {left} s of the video are left after the playhead. Move it earlier to add music there."
        ))
    }

    /// Where files that aren't in the project yet would start: only what they are is known.
    pub fn start_of_files(
        &self,
        kind: MediaKind,
        frame: Frame,
        track: Option<&str>,
    ) -> Planned<Frame> {
        let probe = MediaProbe {
            frames: Some(1.0),
            has_audio: Some(true),
            ..MediaProbe::new()
        };
        let mut media = Media::new("file".to_owned(), kind, "File".to_owned(), String::new());
        media.probe = Some(probe);
        let at = PlaceAt {
            track,
            ..PlaceAt::frame(frame)
        };
        let placement = place_media(self.project(), &[&media], at, &mut HashSet::new())?;
        Ok(placement
            .placed
            .first()
            .map_or(frame, |placed| placed.start))
    }

    /// Adds a sound from the library where a drag lets it go: on the track under it when that has
    /// room there, else on the next free one. Music still ends with the video when it starts before its end.
    pub fn drop_library_sound(
        &self,
        sound: &LibrarySound,
        frame: Frame,
        track: Option<&str>,
    ) -> Planned<Added> {
        let mut taken = taken_ids(self.project());
        let mut ops = Vec::new();
        let new;
        let media = match self.media_from_library(&sound.library_id) {
            Some(media) => media,
            None => {
                let frames = (sound.seconds * self.fps()).floor().max(1.0);
                let id = media_id(&sound.name, &taken);
                let path = sound.path.as_deref().unwrap_or(&sound.name);
                let fields = new_sound(sound, &id, path, frames);
                new =
                    Media::from_value(fields.clone().into()).map_err(|error| error.to_string())?;
                taken.insert(id);
                ops.push(AddMedia::new(fields).into());
                &new
            }
        };
        let frames = known_length(media).ok_or_else(|| no_length(media))?;
        let frame = frame.floor().max(0.0);
        let frames = self.library_length(sound, frame, frames).unwrap_or(frames);
        let part = MediaPart { from: 0.0, frames };
        let at = PlaceAt {
            track,
            part: Some(part),
            ..PlaceAt::frame(frame)
        };
        let placement = place_media(self.project(), &[media], at, &mut taken)?;
        let placed = placement.placed.into_iter().next();
        let placed = placed.ok_or_else(|| no_length(media))?;
        ops.extend(placement.ops);
        let summary = format!("Add {} to the timeline", sound.name);
        Ok(self.added(ops, summary, placed.item, placed.start))
    }

    /// The media that came from an entry of the library.
    pub fn media_from_library(&self, library_id: &str) -> Option<&Media> {
        let is_it = |media: &Media| {
            let source = media.source.as_ref();
            let id = source.and_then(|source| source.extra.get("libraryId"));
            id.and_then(|id| id.as_str()) == Some(library_id)
        };
        let media = self.project().media.iter().map(|media| &**media);
        media.into_iter().find(|media| is_it(media))
    }
}

fn no_length(media: &Media) -> String {
    format!(
        "{} has no known length, so it can't go on the timeline.",
        media.name
    )
}

fn clip_fields(id: &str, media: &Media, from: Frame) -> Fields {
    Fields::new()
        .text("id", id)
        .text("type", "clip")
        .text("media", &media.id)
        .number("in", from)
}

fn new_sound(sound: &LibrarySound, id: &str, path: &str, frames: Frame) -> Object {
    let probe = MediaProbe {
        frames: Some(frames),
        has_audio: Some(true),
        ..MediaProbe::new()
    };
    let source = sound.source.clone();
    let media = Fields::new()
        .text("id", id)
        .text("kind", "audio")
        .text("name", &sound.name)
        .text("path", path)
        .when(source.is_some(), |fields| {
            fields.value("source", source.unwrap_or_default().into())
        })
        .value("probe", probe.to_value());
    media.into_object()
}

/// "m-" and the words of the name, numbered when that is taken.
fn media_id(name: &str, taken: &HashSet<Id>) -> Id {
    let name = name.to_lowercase();
    let words = name.split(|character: char| !character.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let mut stem = words.join("-");
    stem.truncate(LONGEST_ID);
    if stem.is_empty() {
        stem.push_str("music");
    }
    let first = format!("m-{stem}");
    if !taken.contains(&first) {
        return first;
    }
    let mut numbered = (2_u64..).map(|number| format!("m-{stem}-{number}"));
    let id = numbered.find(|id| !taken.contains(id));
    id.expect("a set in memory leaves a number free")
}
