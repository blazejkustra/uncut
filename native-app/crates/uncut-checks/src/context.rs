//! What every rule would otherwise work out again.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use uncut_compat::number::to_text;
use uncut_core::Layout;
use uncut_core::links::Links;
use uncut_core::sound::tracks_on;
use uncut_core::text::{
    SHIPPED_SANS, TextPlacement, has_shipped_fonts, house_font, look_of, look_of_preset, word_count,
};
use uncut_model::{
    Frame, Id, Item, ItemType, Media, MediaKind, ModuleUse, Object, Op, Project, Track, TrackKind,
    UpdateItem,
};

use crate::check::Fix;
use crate::sound::SoundProfile;
use crate::sound::names::{self, SoundName};
use crate::text::{label, seconds};

pub(crate) const FOOTNOTE_LOOK: &str = "text.footnote";
const MONO_NAMES: [&str; 5] = ["mono", "code", "courier", "menlo", "consol"];
const DUCK: &str = "audio.duck";
/// Sizes are judged on a canvas whose shorter side has this many pixels.
const JUDGED_SIDE: f64 = 1080.0;

pub(crate) struct Context<'a> {
    pub project: &'a Project,
    pub fps: f64,
    /// Where the video ends. 0 when nothing is on the timeline.
    pub end: Frame,
    /// The canvas's shorter side against the one sizes are given for.
    pub scale: f64,
    pub profile: SoundProfile,
    /// By track, in the project's order.
    pub lanes: Vec<Lane<'a>>,
    /// The texts of shown text tracks, by when they start.
    pub texts: Vec<ShownText<'a>>,
    media: HashMap<&'a str, SoundMedia<'a>>,
    links: Links<'a>,
    speech: HashSet<&'a str>,
    /// Whether anyone has looked for speech. Names and captions tell of some without that.
    pub knows_speech: bool,
}

pub(crate) struct Lane<'a> {
    pub track: &'a Track,
    pub starts: Vec<Frame>,
    /// Neither mute nor solo silences it.
    pub is_on: bool,
    pub is_music: bool,
    pub is_speech: bool,
    in_order: OnceCell<Vec<Frame>>,
}

#[derive(Clone, Copy)]
pub(crate) struct SoundMedia<'a> {
    pub media: &'a Media,
    pub name: SoundName,
}

pub(crate) struct ShownText<'a> {
    pub item: &'a Item,
    pub track: &'a Track,
    pub start: Frame,
    /// Its words in messages. Empty when it shows none.
    pub label: String,
    pub placement: TextPlacement,
    lane: usize,
}

/// The family a text draws with.
pub(crate) struct Family<'a> {
    /// The app's own two sans faces are one family.
    pub key: &'a str,
    pub name: &'a str,
    /// What the text's style or its look says.
    pub token: &'a str,
    pub is_mono: bool,
}

impl<'a> Context<'a> {
    pub fn new(
        project: &'a Project,
        speech_media: Option<&'a HashSet<Id>>,
        profile: SoundProfile,
    ) -> Self {
        let layout = Layout::new(&project.tracks);
        let known = project.media.iter().map(|media| {
            let name = SoundName::of(media);
            (media.id.as_str(), SoundMedia { media, name })
        });
        let speech = speech_media.into_iter().flatten().map(Id::as_str);
        let captioned = project.tracks.iter().flat_map(|track| &track.items);
        let captioned = captioned.flat_map(|item| item.captioned_media());
        let canvas = &project.canvas;
        let mut context = Self {
            project,
            fps: canvas.fps,
            end: end_of(project, &layout),
            scale: canvas.width.min(canvas.height) / JUDGED_SIDE,
            profile,
            lanes: Vec::new(),
            texts: Vec::new(),
            media: known.collect(),
            links: Links::new(&project.tracks),
            speech: speech.chain(captioned).collect(),
            knows_speech: speech_media.is_some(),
        };
        context.lanes = context.lanes_of(&layout);
        context.texts = context.shown_texts();
        context
    }

    fn lanes_of(&self, layout: &Layout) -> Vec<Lane<'a>> {
        let is_on = tracks_on(self.project);
        let tracks = self.project.tracks.iter().zip(is_on).enumerate();
        let lanes = tracks.map(|(index, (track, is_on))| {
            let is_music = self.is_music_track(track);
            Lane {
                track,
                starts: layout.starts(index).to_vec(),
                is_on,
                is_music,
                is_speech: !is_music && self.is_speech_track(track),
                in_order: OnceCell::new(),
            }
        });
        lanes.collect()
    }

    fn shown_texts(&self) -> Vec<ShownText<'a>> {
        let project = self.project;
        let mut texts = Vec::new();
        for (lane, Lane { track, starts, .. }) in self.lanes.iter().enumerate() {
            let track = *track;
            if track.hidden == Some(true) || track.kind != TrackKind::Text {
                continue;
            }
            let items = track.items.iter().zip(starts);
            for (item, start) in items.filter(|(item, _)| item.item_type == ItemType::Text) {
                texts.push(ShownText {
                    item,
                    track,
                    start: *start,
                    label: label(item.text.as_deref()),
                    placement: TextPlacement::new(
                        item.transform.as_ref(),
                        item.style.as_ref(),
                        &project.canvas,
                        project.theme.as_ref(),
                    ),
                    lane,
                });
            }
        }
        texts.sort_by(|a, b| a.start.total_cmp(&b.start));
        texts
    }

    fn is_music_track(&self, track: &Track) -> bool {
        let plays_music = |item: &Item| {
            let media = self.media_of(item);
            media.is_some_and(|media| media.name.is_music)
        };
        track.kind == TrackKind::Audio
            && (duck_of(track).is_some()
                || names::is_music(&track.name)
                || track.items.iter().any(|item| plays_music(item)))
    }

    fn is_speech_track(&self, track: &Track) -> bool {
        let is_named = |item: &Item| {
            let media = self.media_of(item);
            media.is_some_and(|media| media.name.is_speech)
        };
        names::is_speech(&track.name)
            || track.items.iter().any(|item| is_named(item))
            || (track.is_main() && track.items.iter().any(|item| self.holds_speech(item)))
    }

    fn holds_speech(&self, item: &Item) -> bool {
        let media = item.media.as_deref();
        media.is_some_and(|media| self.speech.contains(media))
    }

    pub fn media_of(&self, item: &Item) -> Option<&SoundMedia<'a>> {
        self.media.get(item.media.as_deref()?)
    }

    /// The media an item sounds with. A speed ramp, which plays silent, doesn't count here.
    pub fn sound_of(&self, item: &Item) -> Option<&SoundMedia<'a>> {
        let may_sound = matches!(item.item_type, ItemType::Clip | ItemType::Audio);
        if !may_sound || item.mute == Some(true) {
            return None;
        }
        let sound = self.media_of(item)?;
        let probe = sound.media.probe.as_ref();
        let has_sound = match sound.media.kind {
            MediaKind::Audio => true,
            MediaKind::Video => probe.is_some_and(|probe| probe.has_audio == Some(true)),
            MediaKind::Image => false,
        };
        has_sound.then_some(sound)
    }

    pub fn sounds(&self, track: &Track) -> bool {
        track.items.iter().any(|item| self.sound_of(item).is_some())
    }

    /// The track of the clip this item is the own sound of.
    pub fn clip_track(&self, item: &Item) -> Option<&'a Track> {
        if item.item_type != ItemType::Audio {
            return None;
        }
        let mut mates = self.links.mates(&item.id);
        let clip = mates
            .find(|mate| mate.item.item_type == ItemType::Clip && mate.item.media == item.media)?;
        Some(clip.track)
    }

    /// The own sound of a main clip whose media is known to hold speech.
    pub fn is_main_speech(&self, item: &Item) -> bool {
        self.holds_speech(item) && self.clip_track(item).is_some_and(Track::is_main)
    }

    /// Every item of the tracks that show a picture, with when it starts.
    pub fn shown_items(&self) -> impl Iterator<Item = (&'a Track, &'a Item, Frame)> {
        let shown = self
            .lanes
            .iter()
            .filter(|lane| lane.track.hidden != Some(true) && lane.track.kind != TrackKind::Audio);
        shown.flat_map(Lane::placed)
    }

    pub fn seconds(&self, frames: Frame) -> String {
        seconds(frames, self.fps)
    }

    /// A text with those that came along in its look, as a kicker with its title.
    pub fn halves<'b>(
        &'b self,
        text: &'b ShownText<'a>,
    ) -> impl Iterator<Item = &'b ShownText<'a>> {
        self.texts.iter().filter(|other| text.is_one_with(other))
    }

    /// The fix that makes a text and its other half `extra` frames longer. None without room for it
    /// on their tracks or before the video's end.
    pub fn longer(&self, text: &ShownText, extra: Frame) -> Option<Fix> {
        let halves = self.halves(text);
        let ops = halves.map(|half| self.lengthen(half, extra));
        let summary = format!(
            "Hold \"{}\" for {}",
            text.label,
            self.seconds(hold_of(text.item) + extra)
        );
        Some(Fix::new(summary, ops.collect::<Option<_>>()?))
    }

    fn lengthen(&self, text: &ShownText, extra: Frame) -> Option<Op> {
        if text.is_locked() || text.track.is_main() || extra <= 0.0 {
            return None;
        }
        let end = text.start + text.item.duration;
        let next = self.lanes[text.lane].next_start(end);
        if next - end < extra || end + extra > self.end {
            return None;
        }
        let mut set = Object::new();
        let duration = uncut_compat::json::number(text.item.duration + extra);
        set.insert("duration".to_owned(), duration);
        Some(update(text.item, set))
    }

    pub fn family_of(&self, item: &'a Item) -> Family<'a> {
        let style = item.style.as_ref();
        let own = style.and_then(|style| style.get("font")?.as_str());
        let theme = self.project.theme.as_ref();
        let token = own.unwrap_or_else(|| house_font(&look_of(style).font, theme));
        let fonts = theme.and_then(|theme| theme.fonts.as_ref());
        let themed = fonts.and_then(|fonts| fonts.get(token));
        let themed = themed.filter(|name| !name.is_empty());
        let name = themed.map_or(token, String::as_str);
        let lower_name = name.to_ascii_lowercase();
        let is_themed = |name: &str| fonts.is_some_and(|fonts| fonts.contains_key(name));
        let is_own_sans =
            token == SHIPPED_SANS && has_shipped_fonts(self.project) && !is_themed("sans");
        let is_house = themed.is_none() && (token == "sans" || token == "DM Sans" || is_own_sans);
        Family {
            key: if is_house { "sans" } else { name },
            name: if is_house { "DM Sans" } else { name },
            token,
            is_mono: token == "mono" || MONO_NAMES.iter().any(|mono| lower_name.contains(mono)),
        }
    }

    /// The small print, which doesn't compete with other texts: in the Footnote look and no bigger.
    pub fn is_footnote(&self, text: &ShownText) -> bool {
        let style = text.item.style.as_ref();
        let preset = style.and_then(|style| style.get("preset")?.as_str());
        let largest = look_of_preset(Some(FOOTNOTE_LOOK)).size * self.project.canvas.height;
        preset == Some(FOOTNOTE_LOOK) && text.placement.size <= largest + 0.5
    }
}

impl<'a> Lane<'a> {
    pub fn placed(&self) -> impl Iterator<Item = (&'a Track, &'a Item, Frame)> {
        let track = self.track;
        let items = track.items.iter().zip(&self.starts);
        items.map(move |(item, start)| (track, item.as_ref(), *start))
    }

    /// When the next item at or after a frame starts. Infinite when none does.
    fn next_start(&self, frame: Frame) -> Frame {
        let starts = self.in_order.get_or_init(|| {
            let mut starts = self.starts.clone();
            starts.sort_by(f64::total_cmp);
            starts
        });
        let next = starts.partition_point(|start| *start < frame);
        starts.get(next).copied().unwrap_or(Frame::INFINITY)
    }

    pub fn gain(&self) -> f64 {
        let mixer = self.track.mixer.as_ref();
        mixer.and_then(|mixer| mixer.gain_db).unwrap_or(0.0)
    }
}

impl ShownText<'_> {
    fn is_one_with(&self, other: &ShownText) -> bool {
        let is_same = self.item.id == other.item.id;
        let is_grouped = self.item.group.is_some() && self.item.group == other.item.group;
        is_same || is_grouped && self.start == other.start
    }

    pub fn is_locked(&self) -> bool {
        is_locked(self.track, self.item)
    }

    pub fn text(&self) -> &str {
        self.item.text.as_deref().unwrap_or_default()
    }

    pub fn end(&self) -> Frame {
        self.start + self.item.duration
    }

    /// Frames it needs to be read twice: three words a second, at least two seconds.
    pub fn frames_to_read(&self, fps: f64) -> Frame {
        (f64::max(2.0, word_count(self.text()) as f64 / 3.0) * fps).ceil()
    }
}

fn end_of(project: &Project, layout: &Layout) -> Frame {
    let mut items = project.tracks.iter().flat_map(|track| &track.items);
    if items.any(|item| item.item_type != ItemType::Captions) {
        layout.duration
    } else {
        0.0
    }
}

pub(crate) fn is_locked(track: &Track, item: &Item) -> bool {
    track.locked == Some(true) || item.locked == Some(true)
}

/// Frames a text is fully on screen: its length without its moves in and out.
pub(crate) fn hold_of(item: &Item) -> Frame {
    let move_length = |slot: &str| {
        let animation = item.animation.as_ref();
        animation.map_or(0.0, |moves| {
            moves.get(slot).map_or(0.0, |module| module.duration)
        })
    };
    f64::max(0.0, item.duration - move_length("in") - move_length("out"))
}

/// The effect that ducks a track, when it's on.
pub(crate) fn duck_of(track: &Track) -> Option<&ModuleUse> {
    let effects = track.mixer.as_ref()?.effects.as_ref()?;
    let mut ducks = effects.iter().filter(|effect| effect.module == DUCK);
    ducks.find(|effect| effect.bypass != Some(true))
}

pub(crate) fn update(item: &Item, set: Object) -> Op {
    UpdateItem::new(item.id.clone(), set).into()
}

/// The set of an update that changes one field.
pub(crate) fn field(name: &str, value: impl Into<serde_json::Value>) -> Object {
    Object::from_iter([(name.to_owned(), value.into())])
}

/// "s", unless there is one.
pub(crate) fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// A frame, as a key or a message names it.
pub(crate) fn frame_text(frame: Frame) -> String {
    to_text(frame)
}

/// The earliest of some frames. Infinite without any.
pub(crate) fn first_of(frames: impl Iterator<Item = Frame>) -> Frame {
    frames.fold(Frame::INFINITY, f64::min)
}
