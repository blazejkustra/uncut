//! FCPXML 1.10: the main track is the spine, other tracks are clips connected to it in lanes, and
//! the files of the media stay where they are.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use uncut_compat::number::to_text;
use uncut_model::timeline::gap_of;
use uncut_model::{Frame, Item, ItemType, Media, MediaKind, Project, TrackKind};

use super::formats::{Formats, FrameLength};
use super::losses::{Warnings, warn_of_dissolve, warn_of_losses};
use super::part::Part;
use super::xml::escaped;
use super::{SourceFile, WrittenTimeline, has_sound};
use crate::Layout;
use crate::plan::item_name;
use crate::sound::tracks_on;

const TITLE_EFFECT: &str =
    ".../Titles.localized/Bumper:Opener.localized/Basic Title.localized/Basic Title.moti";
/// The resources before the media: the timeline's format and the title.
const FIRST_ASSET: usize = 3;

struct Clip<'a> {
    item: &'a Item,
    part: Part,
    is_heard: bool,
}

/// A stretch of the spine: a clip, or nothing.
struct Stretch<'a> {
    clip: Option<Clip<'a>>,
    offset: Frame,
    length: Frame,
}

/// A clip over or under the spine.
struct Connected<'a> {
    clip: Clip<'a>,
    start: Frame,
    lane: i64,
}

struct FcpxmlWriter<'a> {
    project: &'a Project,
    media: HashMap<&'a str, (usize, &'a Media)>,
    frame: FrameLength,
    used: HashSet<&'a str>,
    titles: usize,
    /// By track, whether it is heard.
    tracks_on: Vec<bool>,
    warnings: Warnings,
}

pub(super) fn write(project: &Project, file: &dyn Fn(&Media) -> SourceFile) -> WrittenTimeline {
    let mut media = HashMap::new();
    for (index, one) in project.media.iter().enumerate() {
        media
            .entry(one.id.as_str())
            .or_insert((index + FIRST_ASSET, one.as_ref()));
    }
    let mut writer = FcpxmlWriter {
        project,
        media,
        frame: FrameLength::new(project.canvas.fps),
        used: HashSet::new(),
        titles: 0,
        tracks_on: tracks_on(project),
        warnings: Warnings::new(),
    };
    let layout = Layout::new(&project.tracks);
    let connected = writer.connected(&layout);
    let spine = writer.spine(layout.duration);
    let body = writer.body(&spine, &connected);
    WrittenTimeline {
        text: writer.document(&body, layout.duration, file),
        warnings: writer.warnings.into_iter().collect(),
    }
}

impl<'a> FcpxmlWriter<'a> {
    fn is_usable(&self, item: &Item) -> bool {
        let plays_media = matches!(item.item_type, ItemType::Clip | ItemType::Audio);
        plays_media && self.media_of(item).is_some()
    }

    fn media_of(&self, item: &Item) -> Option<(usize, &'a Media)> {
        self.media.get(item.media.as_deref()?).copied()
    }

    /// None for what doesn't carry over.
    fn clip_of(&mut self, item: &'a Item, track: usize) -> Option<Clip<'a>> {
        warn_of_losses(self.project, item, &mut self.warnings);
        let has_text = item.text.as_ref().is_some_and(|text| !text.is_empty());
        let part = if self.is_usable(item) {
            let (_, media) = self.media_of(item)?;
            let name = item_name(self.project, item);
            Part::new(item, media, &name, &mut self.warnings)
        } else if item.item_type == ItemType::Text && has_text {
            Part::unmapped(item.duration)
        } else {
            return None;
        };
        let plays_sound = item.mute != Some(true) && item.speed_curve().is_none();
        Some(Clip {
            item,
            part,
            is_heard: plays_sound && self.tracks_on[track],
        })
    }

    fn connected(&mut self, layout: &Layout) -> Vec<Connected<'a>> {
        let tracks = &self.project.tracks;
        let main = tracks.iter().position(|track| track.is_main());
        let mut sounds = 0;
        let mut connected = Vec::new();
        for (index, track) in tracks.iter().enumerate() {
            if Some(index) == main {
                continue;
            }
            let lane = if track.kind == TrackKind::Audio {
                sounds += 1;
                -sounds
            } else {
                main.map_or(1, |main| (main as i64 - index as i64).max(1))
            };
            if track.hidden == Some(true) {
                let name = &track.name;
                self.warnings
                    .insert(format!("Hidden track {name} is left out."));
                continue;
            }
            for (item, start) in track.items.iter().zip(layout.starts(index)) {
                if let Some(clip) = self.clip_of(item, index) {
                    if clip.part.duration > 0.0 {
                        connected.push(Connected {
                            clip,
                            start: *start,
                            lane,
                        });
                    }
                } else {
                    let name = item_name(self.project, item);
                    self.warnings.insert(format!(
                        "{name} is left out: only clips, sounds and plain text carry over."
                    ));
                }
            }
        }
        connected
    }

    fn spine(&mut self, duration: Frame) -> Vec<Stretch<'a>> {
        let tracks = &self.project.tracks;
        let main = tracks.iter().position(|track| track.is_main());
        let mut spine = Vec::new();
        let mut end = 0.0;
        let mut add = |clip: Option<Clip<'a>>, length| {
            if length > 0.0 {
                spine.push(Stretch {
                    clip,
                    offset: end,
                    length,
                });
                end += length;
            }
        };
        for item in main.iter().flat_map(|main| &tracks[*main].items) {
            add(None, gap_of(item));
            let is_clip = self.is_usable(item);
            let clip = self.clip_of(item, main.unwrap_or_default());
            let clip = clip.filter(|_| is_clip);
            if clip.is_none() {
                let name = item_name(self.project, item);
                self.warnings.insert(format!(
                    "{name} is a gap in the file: only clips carry over."
                ));
            }
            let played = clip.as_ref().map_or(0.0, |clip| clip.part.duration);
            add(clip, played);
            add(None, item.duration - played);
        }
        let end = spine.last().map_or(0.0, |last| last.offset + last.length);
        if end < duration {
            spine.push(Stretch {
                clip: None,
                offset: end,
                length: duration - end,
            });
        }
        spine
    }

    fn body(&mut self, spine: &[Stretch<'a>], connected: &[Connected<'a>]) -> Vec<String> {
        let mut over: Vec<Vec<&Connected>> = spine.iter().map(|_| Vec::new()).collect();
        for clip in connected {
            let after = spine.partition_point(|stretch| stretch.offset <= clip.start);
            let index = after.checked_sub(1);
            if let Some(index) = index
                && clip.start < spine[index].offset + spine[index].length
            {
                over[index].push(clip);
            }
        }
        let stretches = spine.iter().zip(over);
        stretches
            .map(|(stretch, over)| self.stretch(stretch, &over))
            .collect()
    }

    fn stretch(&mut self, stretch: &Stretch<'a>, over: &[&Connected<'a>]) -> String {
        let clip = stretch.clip.as_ref();
        let source = clip.map_or(0.0, |clip| clip.part.start);
        let mut children = String::new();
        for clip in over {
            let offset = self.frame.time(source + clip.start - stretch.offset);
            let place = format!(r#" lane="{}" offset="{offset}""#, clip.lane);
            children += &if clip.clip.item.item_type == ItemType::Text {
                self.title(clip.clip.item, &place)
            } else {
                self.clip(&clip.clip, &place, "")
            };
        }
        let offset = self.frame.time(stretch.offset);
        let Some(clip) = clip else {
            let length = self.frame.time(stretch.length);
            return format!(
                r#"<gap name="Gap" offset="{offset}" start="0s" duration="{length}">{children}</gap>"#
            );
        };
        let mut written = String::new();
        if let Some(transition) = &clip.item.transition_in {
            let name = item_name(self.project, clip.item);
            warn_of_dissolve(&name, transition, &mut self.warnings);
            let from = self.frame.time(stretch.offset - transition.duration / 2.0);
            let length = self.frame.time(transition.duration);
            written = format!(
                r#"<transition name="Cross Dissolve" offset="{from}" duration="{length}"/>"#
            );
        }
        written + &self.clip(clip, &format!(r#" offset="{offset}""#), &children)
    }

    fn clip(&mut self, clip: &Clip<'a>, place: &str, children: &str) -> String {
        let Clip { item, part, .. } = clip;
        let Some((asset, media)) = self.media_of(item) else {
            return String::new();
        };
        self.used.insert(&media.id);
        let name = escaped(item.name.as_ref().unwrap_or(&media.name));
        let duration = self.frame.time(part.duration);
        let is_sound = item.item_type == ItemType::Audio;
        let mut marks = String::new();
        let element = if media.kind == MediaKind::Image {
            "video"
        } else {
            marks += &format!(r#" start="{}""#, self.frame.time(part.start));
            "asset-clip"
        };
        if media.kind == MediaKind::Video && has_sound(media) {
            marks += match (is_sound, clip.is_heard) {
                (true, _) => r#" srcEnable="audio""#,
                (false, false) => r#" srcEnable="video""#,
                (false, true) => "",
            };
        }
        if is_sound && !clip.is_heard {
            marks += r#" enabled="0""#;
        }
        let map = self.time_map(&part.map, item.keep_pitch != Some(false));
        let gain = item.gain_db.filter(|gain| *gain != 0.0);
        let gain = gain.filter(|_| clip.is_heard && has_sound(media));
        let gain = gain.map_or_else(String::new, |gain| {
            format!(r#"<adjust-volume amount="{}dB"/>"#, to_text(gain))
        });
        format!(
            r#"<{element} ref="r{asset}" name="{name}" duration="{duration}"{marks}{place}>{map}{gain}{children}</{element}>"#
        )
    }

    fn time_map(&self, map: &[(Frame, Frame)], keeps_pitch: bool) -> String {
        if map.is_empty() {
            return String::new();
        }
        let points = map.iter().map(|(time, value)| {
            let (time, value) = (self.frame.fine_time(*time), self.frame.fine_time(*value));
            format!(r#"<timept time="{time}" value="{value}" interp="linear"/>"#)
        });
        let points: String = points.collect();
        let pitch = if keeps_pitch {
            ""
        } else {
            r#" preservesPitch="0""#
        };
        format!("<timeMap{pitch}>{points}</timeMap>")
    }

    fn title(&mut self, item: &Item, place: &str) -> String {
        self.titles += 1;
        let number = self.titles;
        let name = escaped(item.name.as_deref().unwrap_or("Title"));
        let duration = self.frame.time(item.duration);
        let text = escaped(item.text.as_deref().unwrap_or_default());
        format!(
            r#"<title ref="r2" name="{name}" duration="{duration}"{place}><text><text-style ref="ts{number}">{text}</text-style></text><text-style-def id="ts{number}"><text-style font="Helvetica" fontSize="63"/></text-style-def></title>"#
        )
    }

    fn asset(&self, index: usize, media: &Media, file: &SourceFile, format: &str) -> String {
        let name = escaped(&media.name);
        let length = match media.kind {
            MediaKind::Image => "0s".to_owned(),
            _ => {
                let probe = media.probe.as_ref();
                let frames = probe.and_then(|probe| probe.frames);
                self.frame.time(frames.unwrap_or(0.0))
            }
        };
        let picture = match media.kind {
            MediaKind::Audio => String::new(),
            _ => format!(r#" hasVideo="1" format="{format}""#),
        };
        let sound = if has_sound(media) {
            let SourceFile { channels, rate, .. } = file;
            format!(
                r#" hasAudio="1" audioSources="1" audioChannels="{channels}" audioRate="{rate}""#
            )
        } else {
            String::new()
        };
        let address = escaped(&file_address(&file.path));
        format!(
            r#"<asset id="r{index}" name="{name}" start="0s" duration="{length}"{picture}{sound}><media-rep kind="original-media" src="{address}"/></asset>"#
        )
    }

    fn document(
        &self,
        body: &[String],
        duration: Frame,
        file: &dyn Fn(&Media) -> SourceFile,
    ) -> String {
        let name = escaped(&self.project.name);
        let duration = self.frame.time(duration);
        let media = self.project.media.iter().enumerate();
        let used = media.filter(|(_, media)| self.used.contains(media.id.as_str()));
        let last_asset = FIRST_ASSET + self.project.media.len() - 1;
        let mut formats = Formats::new(&self.project.canvas, last_asset);
        let assets = used.map(|(index, media)| {
            let format = match media.kind {
                MediaKind::Audio => String::new(),
                _ => formats.of_media(media),
            };
            self.asset(index + FIRST_ASSET, media, &file(media), &format)
        });
        let assets: Vec<_> = assets.collect();
        let mut lines = vec![
            r#"<?xml version="1.0" encoding="UTF-8"?>"#.to_owned(),
            "<!DOCTYPE fcpxml>".to_owned(),
            r#"<fcpxml version="1.10">"#.to_owned(),
            "<resources>".to_owned(),
            formats.timeline(),
            format!(r#"<effect id="r2" name="Basic Title" uid="{TITLE_EFFECT}"/>"#),
        ];
        lines.extend(formats.others());
        lines.extend(assets);
        lines.extend([
            "</resources>".to_owned(),
            "<library>".to_owned(),
            format!(r#"<event name="{name}">"#),
            format!(r#"<project name="{name}">"#),
            format!(
                r#"<sequence format="r1" duration="{duration}" tcStart="0s" tcFormat="NDF" audioLayout="stereo" audioRate="48k">"#
            ),
            "<spine>".to_owned(),
        ]);
        lines.extend_from_slice(body);
        let ends = ["spine", "sequence", "project", "event", "library", "fcpxml"];
        lines.extend(ends.map(|name| format!("</{name}>")));
        lines.push(String::new());
        lines.join("\n")
    }
}

fn file_address(path: &str) -> String {
    let mut address = "file://".to_owned();
    for byte in path.bytes() {
        let is_plain = byte.is_ascii_alphanumeric() || b";,/:@&=+$-_.!~*'()".contains(&byte);
        if is_plain {
            address.push(char::from(byte));
        } else {
            let _ = write!(address, "%{byte:02X}");
        }
    }
    address
}
