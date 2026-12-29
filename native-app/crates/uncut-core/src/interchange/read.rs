//! The first sequence of an FCPXML file as a flat list of clips. The file counts in seconds, a
//! project in frames.

use std::collections::HashMap;
use std::sync::LazyLock;

use percent_encoding::percent_decode_str;
use uncut_compat::number::{parse, round, to_text};
use uncut_compat::pattern::{self, Regex};
use uncut_model::{Canvas, Frame};
use url::Url;

use super::losses::Warnings;
use super::xml::{self, Element, XmlError};
use crate::plan::{FASTEST, SLOWEST};

/// A file with more isn't read.
pub const MOST_CLIPS: usize = 10_000;

const RATES: [f64; 8] = [23.976, 24.0, 25.0, 29.97, 30.0, 50.0, 59.94, 60.0];
const CLIPS: [&str; 5] = ["asset-clip", "video", "audio", "title", "clip"];
const NESTED: [&str; 5] = ["ref-clip", "sync-clip", "mc-clip", "auditions", "spine"];

static TIME: LazyLock<Regex> = LazyLock::new(|| compiled(r"^(-?[0-9.]+)(?:/([0-9]+))?s$"));
static VOLUME: LazyLock<Regex> = LazyLock::new(|| compiled(r"^(-?[0-9.]+)dB$"));

/// What a timeline file says to play.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineFile {
    pub name: String,
    /// None when the file doesn't say how large the picture is.
    pub canvas: Option<Canvas>,
    pub fps: f64,
    pub clips: Vec<TimelineClip>,
    /// What was passed over, a sentence each.
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineClip {
    pub plays: TimelineSource,
    pub name: Option<String>,
    /// 0 is the main track, lanes above it show pictures, those below are heard.
    pub lane: f64,
    pub start: Frame,
    /// The first frame of the file that plays.
    pub in_frame: Frame,
    pub duration: Frame,
    pub speed: f64,
    /// Its picture shows and its sound isn't heard.
    pub is_muted: bool,
    pub gain_db: Option<f64>,
    /// How long it dissolves in.
    pub dissolve: Option<Frame>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TimelineSource {
    /// The path of a file on this computer.
    File(String),
    Title(String),
}

fn compiled(pattern: &str) -> Regex {
    pattern::compile(pattern).expect("a fixed pattern compiles")
}

/// The timeline in the text of a file, or a sentence that says why there is none.
pub fn read_fcpxml(source: &str) -> Result<TimelineFile, &'static str> {
    let root = xml::parse(source).map_err(|error| match error {
        XmlError::Malformed => "That isn't an FCPXML file.",
        XmlError::TooDeep => "That FCPXML file has clips in clips in clips: more than Uncut reads.",
        XmlError::TooLong => "That FCPXML file has more in it than Uncut reads.",
    })?;
    if root.name != "fcpxml" {
        return Err("That isn't an FCPXML file.");
    }
    let sequence = root.find("sequence");
    let spine = sequence.and_then(|sequence| sequence.find("spine"));
    let (Some(sequence), Some(spine), Some(resources)) = (sequence, spine, root.child("resources"))
    else {
        return Err("That FCPXML file has no timeline.");
    };
    let mut reader = Reader::new(sequence, resources);
    reader.read_spine(spine, seconds(sequence.attribute("tcStart")));
    if reader.clips.len() > MOST_CLIPS {
        return Err("That FCPXML file has more than 10,000 clips, which is more than Uncut reads.");
    }
    let project = root.find("project");
    let name = project.and_then(|project| project.attribute("name"));
    let name = name.or_else(|| sequence.attribute("name"));
    Ok(TimelineFile {
        name: name.unwrap_or("Timeline").to_owned(),
        canvas: reader.canvas,
        fps: reader.rate,
        clips: reader.clips,
        warnings: reader.warnings.into_iter().collect(),
    })
}

/// "3003/30000s" and "12s". What can't be read is 0.
fn seconds(value: Option<&str>) -> f64 {
    let parts = value.and_then(|value| TIME.captures(value));
    let Some(parts) = parts else {
        return 0.0;
    };
    let number = |index| parts.get(index).map_or(1.0, |part| parse(part.as_str()));
    let time = number(1) / number(2);
    if time.is_finite() { time } else { 0.0 }
}

struct Reader<'a> {
    /// By id. An element without one is found by those who name none.
    resources: HashMap<Option<&'a str>, &'a Element<'a>>,
    canvas: Option<Canvas>,
    rate: f64,
    per_second: f64,
    clips: Vec<TimelineClip>,
    warnings: Warnings,
}

impl<'a> Reader<'a> {
    fn new(sequence: &'a Element, resources: &'a Element<'a>) -> Self {
        let by_id = resources.children.iter();
        let resources: HashMap<_, _> = by_id.map(|it| (it.attribute("id"), it)).collect();
        let format = resources.get(&sequence.attribute("format"));
        let of_format = |name| format.and_then(|format| format.attribute(name));
        let frame = Some(seconds(of_format("frameDuration"))).filter(|it| *it != 0.0);
        let frame = frame.unwrap_or(1.0 / 30.0);
        let off = |rate: f64| (rate - 1.0 / frame).abs();
        let nearer = |best, rate| if off(rate) < off(best) { rate } else { best };
        let rate = RATES.into_iter().fold(RATES[0], nearer);
        let side = |name| of_format(name).map(parse).filter(|side| *side > 0.0);
        let size = side("width").zip(side("height"));
        let is_listed = off(rate) < 0.01;
        let mut warnings = Warnings::new();
        if !is_listed {
            let own = to_text(round(100.0 / frame) / 100.0);
            let rate = to_text(rate);
            warnings.insert(format!(
                "The file runs at {own} fps, which a project can't, so it's timed at {rate} fps."
            ));
        }
        Self {
            resources,
            canvas: size.map(|(width, height)| Canvas::new(width, height, rate)),
            rate,
            per_second: if is_listed { 1.0 / frame } else { rate },
            clips: Vec::new(),
            warnings,
        }
    }

    fn frames(&self, seconds: f64) -> Frame {
        round(seconds * self.per_second)
    }

    fn read_spine(&mut self, spine: &Element, timecode_start: f64) {
        let mut end = 0.0;
        let mut dissolve = None;
        for node in &spine.children {
            let duration = seconds(node.attribute("duration"));
            if node.name == "transition" {
                dissolve = Some(self.frames(duration)).filter(|frames| *frames != 0.0);
                continue;
            }
            let at = node.attribute("offset").map_or(end, |offset| {
                (seconds(Some(offset)) - timecode_start).max(0.0)
            });
            if CLIPS.contains(&node.name) {
                self.add(node, at, 0.0, dissolve);
            } else {
                self.warn_of_nested(node);
            }
            dissolve = None;
            self.read_connected(node, at);
            end = at + duration;
        }
    }

    fn read_connected(&mut self, node: &Element, at: f64) {
        let own_start = seconds(node.attribute("start"));
        for child in &node.children {
            let lane = child.attribute("lane").map(parse);
            match lane.filter(|_| CLIPS.contains(&child.name)) {
                Some(lane) => {
                    let lane = if lane.is_nan() || lane == 0.0 {
                        1.0
                    } else {
                        lane
                    };
                    let at = at + seconds(child.attribute("offset")) - own_start;
                    self.add(child, at, lane, None);
                }
                None => self.warn_of_nested(child),
            }
        }
    }

    /// The second of the file at which a clip starts by its time map, and its speed. A project takes
    /// an even speed from a file.
    fn retimed(&mut self, map: &Element, start: f64, name: &str) -> (f64, f64) {
        let points = map.children.iter().filter(|node| node.name == "timept");
        let second = |point: &Element, key| seconds(point.attribute(key));
        let points: Vec<_> = points
            .map(|point| (second(point, "time"), second(point, "value")))
            .collect();
        let after = points.partition_point(|(time, _)| *time <= start);
        let after = after.min(points.len().saturating_sub(1)).max(1);
        let (Some(from), Some(to)) = (points.get(after - 1), points.get(after)) else {
            return (start, 1.0);
        };
        let exact = (to.1 - from.1) / (to.0 - from.0);
        let entry = from.1 + (start - from.0) * exact;
        let speed = round(exact * 1000.0) / 1000.0;
        if points.len() == 2 && (SLOWEST..=FASTEST).contains(&speed) {
            return (entry, speed);
        }
        self.warnings.insert(format!(
            "{name} plays at its normal speed: only an even speed from {SLOWEST}× to {FASTEST}× carries over."
        ));
        (if entry.is_finite() { entry } else { 0.0 }, 1.0)
    }

    fn warn_of_nested(&mut self, node: &Element) {
        if NESTED.contains(&node.name) {
            let name = node.attribute("name").unwrap_or(node.name);
            self.warnings.insert(format!(
                "{name} is left out: compound, sync and multicam clips don't carry over."
            ));
        }
    }

    fn add(&mut self, node: &Element, at: f64, lane: f64, dissolve: Option<Frame>) {
        let name = node.attribute("name");
        let duration = self.frames(seconds(node.attribute("duration")));
        if duration <= 0.0 {
            return;
        }
        let mut clip = TimelineClip {
            plays: TimelineSource::Title(String::new()),
            name: name.filter(|name| !name.is_empty()).map(str::to_owned),
            lane,
            start: self.frames(at),
            in_frame: 0.0,
            duration,
            speed: 1.0,
            is_muted: false,
            gain_db: None,
            dissolve: None,
        };
        if node.name == "title" {
            let text = node.find("text-style").map(|style| style.text.as_str());
            let text = text.or(name).unwrap_or_default();
            clip.plays = TimelineSource::Title(text.to_owned());
            self.clips.push(clip);
            return;
        }
        let media = media_node(node);
        let asset = self
            .resources
            .get(&Some(media.attribute("ref").unwrap_or_default()));
        let Some(path) = asset.and_then(|asset| path_of(asset)) else {
            let name = name.unwrap_or("A clip");
            self.warnings
                .insert(format!("{name} is left out: it names no local file."));
            return;
        };
        let asset_start = asset.and_then(|asset| asset.attribute("start"));
        let start = node.attribute("start").or_else(|| media.attribute("start"));
        clip.plays = TimelineSource::File(path);
        let mut from = seconds(start);
        if let Some(map) = node.child("timeMap") {
            (from, clip.speed) = self.retimed(map, from, clip_name(&clip));
        }
        clip.in_frame = self.frames((from - seconds(asset_start)).max(0.0));
        let is_off = lane < 0.0 && node.attribute("enabled") == Some("0");
        clip.is_muted = is_off || node.attribute("srcEnable") == Some("video");
        clip.dissolve = dissolve;
        let volume = node.child("adjust-volume");
        clip.gain_db = volume.and_then(|volume| decibels(volume.attribute("amount")?));
        self.clips.push(clip);
    }
}

fn clip_name(clip: &TimelineClip) -> &str {
    clip.name.as_deref().unwrap_or("A clip")
}

/// A `clip` wraps the element that plays a file.
fn media_node<'a>(node: &'a Element<'a>) -> &'a Element<'a> {
    let is_media = |child: &&Element| matches!(child.name, "video" | "audio");
    let inside = node.children.iter().find(is_media);
    inside.filter(|_| node.name == "clip").unwrap_or(node)
}

/// Where the file of an asset is. None when it isn't on this computer.
fn path_of(asset: &Element) -> Option<String> {
    let of_media = || asset.child("media-rep")?.attribute("src");
    let address = asset.attribute("src").or_else(of_media)?;
    let read = Url::parse(address).ok()?;
    if read.scheme() != "file" || has_broken_escape(read.path()) {
        return None;
    }
    let path = percent_decode_str(read.path()).decode_utf8().ok()?;
    Some(more_slashes(address) + &path)
}

/// Those at the start of a path after the first, which `Url` drops from the address of a file.
fn more_slashes(address: &str) -> String {
    let path = address.split_once("://").map_or("", |(_, after)| after);
    let path = path.trim_start_matches(|letter| letter != '/');
    let slashes = path.len() - path.trim_start_matches('/').len();
    "/".repeat(slashes.saturating_sub(1))
}

fn has_broken_escape(path: &str) -> bool {
    let mut after = path.split('%').skip(1).map(str::as_bytes);
    after.any(|after| after.len() < 2 || !after[..2].iter().all(u8::is_ascii_hexdigit))
}

fn decibels(amount: &str) -> Option<f64> {
    let parts = VOLUME.captures(amount)?;
    parts.get(1).map(|number| parse(number.as_str()))
}
