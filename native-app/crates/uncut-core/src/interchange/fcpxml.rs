//! FCPXML 1.10: the main track is the spine, other tracks are clips connected to it in lanes, and
//! the files of the media stay where they are.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use uncut_compat::number::{round, to_text};
use uncut_model::timeline::gap_of;
use uncut_model::{Frame, Item, ItemType, Media, MediaKind, Project, TrackKind};

use super::WrittenTimeline;
use super::losses::{Warnings, name_of, warn_of_dissolve, warn_of_losses};
use super::xml::escaped;
use crate::Layout;

const TITLE_EFFECT: &str =
    ".../Titles.localized/Bumper:Opener.localized/Basic Title.localized/Basic Title.moti";
/// The resources before the media: the format and the title.
const FIRST_ASSET: usize = 3;

/// How long a frame is, as a fraction of a second. The NTSC rates have 1001 thousandths of it.
#[derive(Clone, Copy)]
struct FrameLength {
    part: f64,
    whole: f64,
}

impl FrameLength {
    fn new(fps: f64) -> Self {
        let whole = round(fps);
        if (whole - fps).abs() < 1e-6 {
            Self {
                part: 100.0,
                whole: whole * 100.0,
            }
        } else {
            Self {
                part: 1001.0,
                whole: whole * 1000.0,
            }
        }
    }

    /// Counts half frames: a dissolve begins on one when it is odd.
    fn time(self, frames: Frame) -> String {
        if frames == 0.0 {
            return "0s".to_owned();
        }
        let halves = to_text(round(frames * 2.0) * self.part);
        format!("{halves}/{}s", to_text(self.whole * 2.0))
    }
}

/// A stretch of the spine: a clip, or nothing.
struct Stretch<'a> {
    item: Option<&'a Item>,
    offset: Frame,
    length: Frame,
}

/// A clip over or under the spine.
struct Connected<'a> {
    item: &'a Item,
    start: Frame,
    lane: i64,
}

struct FcpxmlWriter<'a> {
    project: &'a Project,
    media: HashMap<&'a str, (usize, &'a Media)>,
    frame: FrameLength,
    used: HashSet<&'a str>,
    titles: usize,
    warnings: Warnings,
}

pub(super) fn write(project: &Project, path: &dyn Fn(&Media) -> String) -> WrittenTimeline {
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
        warnings: Warnings::new(),
    };
    let layout = Layout::new(&project.tracks);
    let connected = writer.connected(&layout);
    let spine = writer.spine(layout.duration);
    let body = writer.body(&spine, &connected);
    WrittenTimeline {
        text: writer.document(&body, layout.duration, path),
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
                warn_of_losses(item, &mut self.warnings);
                let has_text = item.text.as_ref().is_some_and(|text| !text.is_empty());
                if self.is_usable(item) || (item.item_type == ItemType::Text && has_text) {
                    connected.push(Connected {
                        item,
                        start: *start,
                        lane,
                    });
                } else {
                    let name = name_of(item);
                    self.warnings.insert(format!(
                        "{name} is left out: only clips, sounds and plain text carry over."
                    ));
                }
            }
        }
        connected
    }

    fn spine(&mut self, duration: Frame) -> Vec<Stretch<'a>> {
        let main = self.project.main_track();
        let mut spine = Vec::new();
        let mut end = 0.0;
        let mut add = |item, length| {
            spine.push(Stretch {
                item,
                offset: end,
                length,
            });
            end += length;
        };
        for item in main.iter().flat_map(|main| &main.items) {
            warn_of_losses(item, &mut self.warnings);
            let gap = gap_of(item);
            if gap > 0.0 {
                add(None, gap);
            }
            let is_usable = self.is_usable(item);
            if !is_usable {
                let name = name_of(item);
                self.warnings.insert(format!(
                    "{name} is a gap in the file: only clips carry over."
                ));
            }
            add(is_usable.then_some(item.as_ref()), item.duration);
        }
        if end < duration {
            spine.push(Stretch {
                item: None,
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
        let source = stretch.item.and_then(|item| item.in_frame).unwrap_or(0.0);
        let mut children = String::new();
        for clip in over {
            let offset = self.frame.time(source + clip.start - stretch.offset);
            let place = format!(r#" lane="{}" offset="{offset}""#, clip.lane);
            children += &if clip.item.item_type == ItemType::Text {
                self.title(clip.item, &place)
            } else {
                self.clip(clip.item, &place, "")
            };
        }
        let offset = self.frame.time(stretch.offset);
        let Some(item) = stretch.item else {
            let length = self.frame.time(stretch.length);
            return format!(
                r#"<gap name="Gap" offset="{offset}" start="0s" duration="{length}">{children}</gap>"#
            );
        };
        let mut written = String::new();
        if let Some(transition) = &item.transition_in {
            warn_of_dissolve(item, transition, &mut self.warnings);
            let from = self.frame.time(stretch.offset - transition.duration / 2.0);
            let length = self.frame.time(transition.duration);
            written = format!(
                r#"<transition name="Cross Dissolve" offset="{from}" duration="{length}"/>"#
            );
        }
        written + &self.clip(item, &format!(r#" offset="{offset}""#), &children)
    }

    fn clip(&mut self, item: &Item, place: &str, children: &str) -> String {
        let Some((asset, media)) = self.media_of(item) else {
            return String::new();
        };
        self.used.insert(&media.id);
        let name = escaped(item.name.as_ref().unwrap_or(&media.name));
        let duration = self.frame.time(item.duration);
        let (element, start) = match media.kind {
            MediaKind::Image => ("video", String::new()),
            _ => {
                let start = self.frame.time(item.in_frame.unwrap_or(0.0));
                ("asset-clip", format!(r#" start="{start}""#))
            }
        };
        let gain = item.gain_db.filter(|gain| *gain != 0.0);
        let gain = gain.map_or_else(String::new, |gain| {
            format!(r#"<adjust-volume amount="{}dB"/>"#, to_text(gain))
        });
        format!(
            r#"<{element} ref="r{asset}" name="{name}" duration="{duration}"{start}{place}>{gain}{children}</{element}>"#
        )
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

    fn asset(&self, index: usize, media: &Media, path: &dyn Fn(&Media) -> String) -> String {
        let probe = media.probe.as_ref();
        let name = escaped(&media.name);
        let length = match media.kind {
            MediaKind::Image => "0s".to_owned(),
            _ => {
                let frames = probe.and_then(|probe| probe.frames);
                self.frame.time(frames.unwrap_or(0.0))
            }
        };
        let is_silent = probe.is_some_and(|probe| probe.has_audio == Some(false));
        let has_sound = match media.kind {
            MediaKind::Audio => true,
            MediaKind::Video => !is_silent,
            MediaKind::Image => false,
        };
        let picture = match media.kind {
            MediaKind::Audio => "",
            _ => r#" hasVideo="1" format="r1""#,
        };
        let sound = if has_sound {
            r#" hasAudio="1" audioSources="1" audioChannels="2" audioRate="48000""#
        } else {
            ""
        };
        let address = escaped(&file_address(&path(media)));
        format!(
            r#"<asset id="r{index}" name="{name}" start="0s" duration="{length}"{picture}{sound}><media-rep kind="original-media" src="{address}"/></asset>"#
        )
    }

    fn document(
        &self,
        body: &[String],
        duration: Frame,
        path: &dyn Fn(&Media) -> String,
    ) -> String {
        let FrameLength { part, whole } = self.frame;
        let (part, whole) = (to_text(part), to_text(whole));
        let canvas = &self.project.canvas;
        let (width, height) = (to_text(canvas.width), to_text(canvas.height));
        let name = escaped(&self.project.name);
        let duration = self.frame.time(duration);
        let media = self.project.media.iter().enumerate();
        let used = media.filter(|(_, media)| self.used.contains(media.id.as_str()));
        let assets = used.map(|(index, media)| self.asset(index + FIRST_ASSET, media, path));
        let mut lines = vec![
            r#"<?xml version="1.0" encoding="UTF-8"?>"#.to_owned(),
            "<!DOCTYPE fcpxml>".to_owned(),
            r#"<fcpxml version="1.10">"#.to_owned(),
            "<resources>".to_owned(),
            format!(
                r#"<format id="r1" frameDuration="{part}/{whole}s" width="{width}" height="{height}" colorSpace="1-1-1 (Rec. 709)"/>"#
            ),
            format!(r#"<effect id="r2" name="Basic Title" uid="{TITLE_EFFECT}"/>"#),
        ];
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
