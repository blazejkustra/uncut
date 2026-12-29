use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::json::{self, Object};

use crate::fields::{FieldError, JsonField, json_struct, json_texts};

pub type Id = String;
pub type ModuleId = String;

/// Frames at the canvas's rate. Whole in a valid project. A double, as in the TypeScript app:
/// previews ask between frames, and the format allows whole numbers beyond 64 bits.
pub type Frame = f64;

json_texts! { ItemType: "an item type" {
    Clip = "clip",
    Component = "component",
    Graphic = "graphic",
    Text = "text",
    Captions = "captions",
    Audio = "audio",
    Sequence = "sequence",
} }

json_texts! { TrackKind: "a track kind" {
    Video = "video",
    Text = "text",
    Audio = "audio",
} }

json_texts! { TrackRole: "a track role" {
    Main = "main",
} }

json_texts! { MediaKind: "a media kind" {
    Video = "video",
    Image = "image",
    Audio = "audio",
} }

json_texts! { Fit: "contain, cover or fill" {
    Contain = "contain",
    Cover = "cover",
    Fill = "fill",
} }

json_texts! {
    /// How a value moves from one key to the next. The springs run on their own time.
    KeyEase: "an ease" {
        Linear = "linear",
        In = "in",
        Out = "out",
        InOut = "inOut",
        Spring = "spring",
        SpringSnap = "spring.snap",
        SpringSettle = "spring.settle",
        SpringLand = "spring.land",
        SpringBounce = "spring.bounce",
    }
}

json_texts! {
    /// How the speed changes from one key of a ramp to the next.
    RampEase: "an ease" {
        Linear = "linear",
        In = "in",
        Out = "out",
        InOut = "inOut",
    }
}

json_texts! { CaptionMode: "a caption mode" {
    Line = "line",
    Word = "word",
    Single = "single",
} }

json_texts! { SectionState: "locked or redo" {
    Locked = "locked",
    Redo = "redo",
} }

json_struct! { Canvas {
    width: f64 = "width",
    height: f64 = "height",
    /// One of 23.976, 24, 25, 29.97, 30, 50, 59.94 and 60, as stored.
    fps: f64 = "fps",
    ;
    background: String = "background",
} }

json_struct! { ModuleUse {
    module: ModuleId = "module",
    ;
    params: Object = "params",
    bypass: bool = "bypass",
} }

json_struct! { TimedModule {
    module: ModuleId = "module",
    duration: Frame = "duration",
    ;
    params: Object = "params",
} }

json_struct! {
    /// Colour tags as ffprobe names them.
    MediaColour {
        ;
        transfer: String = "transfer",
        primaries: String = "primaries",
        matrix: String = "matrix",
        bit_depth: f64 = "bitDepth",
    }
}

json_struct! { MediaProbe {
    ;
    frames: Frame = "frames",
    fps: f64 = "fps",
    width: f64 = "width",
    height: f64 = "height",
    has_audio: bool = "hasAudio",
    colour: MediaColour = "colour",
} }

json_struct! {
    /// Where a media came from. What the module says beyond its id is in `extra`.
    MediaSource {
        module: ModuleId = "module",
        ;
    }
}

json_struct! { Media {
    id: Id = "id",
    kind: MediaKind = "kind",
    name: String = "name",
    path: String = "path",
    ;
    source: MediaSource = "source",
    probe: MediaProbe = "probe",
} }

json_struct! {
    /// A colour table of the project: size³ RGB triples of little-endian 16-bit words in base64.
    ProjectLut {
        id: Id = "id",
        name: String = "name",
        size: f64 = "size",
        data: String = "data",
        ;
    }
}

json_struct! { Transform {
    ;
    x: f64 = "x",
    y: f64 = "y",
    w: f64 = "w",
    h: f64 = "h",
    scale: f64 = "scale",
    /// The scale is that of the box too, which else cuts the zoomed picture off.
    scale_box: bool = "scaleBox",
    rotate: f64 = "rotate",
    opacity: f64 = "opacity",
    fit: Fit = "fit",
    radius: f64 = "radius",
} }

json_struct! { Keyframe {
    frame: Frame = "frame",
    ;
    ease: KeyEase = "ease",
    x: f64 = "x",
    y: f64 = "y",
    scale: f64 = "scale",
    opacity: f64 = "opacity",
    mask_x: f64 = "maskX",
    mask_y: f64 = "maskY",
    mask_w: f64 = "maskW",
    mask_h: f64 = "maskH",
} }

json_struct! { SpeedKey {
    /// From the clip's start. A cut piece keeps the keys outside its own frames.
    frame: Frame = "frame",
    speed: f64 = "speed",
    ;
    ease: RampEase = "ease",
} }

json_struct! { MadeFor {
    width: f64 = "width",
    height: f64 = "height",
    /// What the item had on that canvas. Null where it had nothing.
    was: Object = "was",
    /// The print of what it got in its place. Only true while the item still has that.
    got: String = "got",
    ;
    /// What it got, under the same names. After a change it tells what is still as it was given.
    gave: Object = "gave",
} }

json_struct! { SpeedSpan {
    /// Of the media, played before the length was rounded.
    frames: Frame = "frames",
    /// What the item has to have for this to be true.
    speed: f64 = "speed",
    duration: Frame = "duration",
    ;
} }

json_struct! { GainKey {
    frame: Frame = "frame",
    db: f64 = "db",
    ;
} }

json_struct! {
    /// At the item's frame `at`, a graphic's own time jumps ahead by `frames`.
    Skip {
        at: Frame = "at",
        frames: Frame = "frames",
        ;
    }
}

json_struct! {
    /// An edit of one element of a graphic. `from`, `in` and `out` are the graphic's own frames.
    GraphicElementEdit {
        ;
        from: Vec<Frame> = "from",
        in_frame: Frame = "in",
        out_frame: Frame = "out",
        hidden: bool = "hidden",
        text: String = "text",
        source_length: f64 = "sourceLength",
        color: String = "color",
        x: f64 = "x",
        y: f64 = "y",
        scale: f64 = "scale",
        opacity: f64 = "opacity",
    }
}

json_struct! {
    /// A word of a transcript, in seconds of its media.
    CaptionWord {
        text: String = "text",
        start: f64 = "start",
        end: f64 = "end",
        ;
        filler: bool = "filler",
        /// The media it's from, when captions hold the words of several and it isn't the first.
        source: String = "source",
    }
}

json_struct! { CaptionEdit {
    word: f64 = "word",
    text: String = "text",
    ;
} }

json_struct! {
    /// What a stretch of captions says in another language. `from` and `to` are its first and last
    /// word.
    CaptionTranslation {
        from: f64 = "from",
        to: f64 = "to",
        text: String = "text",
        /// What the words said when they were translated.
        original: String = "original",
        ;
        /// Words in between that weren't heard then.
        without: Vec<f64> = "without",
    }
}

json_struct! { CaptionLanguage {
    language: String = "language",
    cards: Vec<CaptionTranslation> = "cards",
    ;
} }

json_struct! { CaptionLines {
    ;
    max_chars: f64 = "maxChars",
    max_lines: f64 = "maxLines",
    max_seconds: f64 = "maxSeconds",
    max_words: f64 = "maxWords",
    pause: f64 = "pause",
} }

json_struct! { Item {
    id: Id = "id",
    item_type: ItemType = "type",
    duration: Frame = "duration",
    ;
    name: String = "name",
    /// Free tracks only.
    start: Frame = "start",
    /// Main track only: empty frames before the item.
    gap: Frame = "gap",
    locked: bool = "locked",
    group: String = "group",
    /// Of an item that went along with a new shape of the film.
    made_for: MadeFor = "madeFor",
    transform: Transform = "transform",
    keys: Vec<Keyframe> = "keys",
    transition_in: TimedModule = "transitionIn",
    /// By slot: in, out and loop.
    animation: IndexMap<String, TimedModule> = "animation",
    effects: Vec<ModuleUse> = "effects",
    sequence: Id = "sequence",
    media: Id = "media",
    /// The first frame of the media, or of the sequence, that plays.
    in_frame: Frame = "in",
    speed: f64 = "speed",
    keep_pitch: bool = "keepPitch",
    /// Wins over `speed`.
    speed_keys: Vec<SpeedKey> = "speedKeys",
    speed_span: SpeedSpan = "speedSpan",
    /// `in_frame` then counts from the media's end.
    reverse: bool = "reverse",
    mute: bool = "mute",
    link: String = "link",
    /// The one-way link of old projects.
    linked_to: Id = "linkedTo",
    gain_db: f64 = "gainDb",
    component: ModuleId = "component",
    props: Object = "props",
    src: String = "src",
    skips: Vec<Skip> = "skips",
    elements: IndexMap<String, GraphicElementEdit> = "elements",
    motion_blur: bool = "motionBlur",
    text: String = "text",
    /// As stored: a captions item may hold anything here.
    style: Object = "style",
    source: Id = "source",
    mode: CaptionMode = "mode",
    words: Vec<CaptionWord> = "words",
    edits: Vec<CaptionEdit> = "edits",
    breaks: Vec<f64> = "breaks",
    lines: CaptionLines = "lines",
    hide_fillers: bool = "hideFillers",
    covers_main: bool = "coversMain",
    any_track: bool = "anyTrack",
    /// The one the words are spoken in.
    language: String = "language",
    translations: Vec<CaptionLanguage> = "translations",
    /// The languages in the picture, "spoken" for the words themselves.
    shown: Vec<String> = "shown",
    /// "bottom" on a drawn caption card, never in a project.
    anchor: String = "anchor",
    fade_in: Frame = "fadeIn",
    fade_out: Frame = "fadeOut",
    loops: bool = "loop",
    hold: bool = "hold",
    gain_keys: Vec<GainKey> = "gainKeys",
} }

json_struct! { Mixer {
    ;
    gain_db: f64 = "gainDb",
    pan: f64 = "pan",
    mute: bool = "mute",
    linked_to: Id = "linkedTo",
    solo: bool = "solo",
    effects: Vec<ModuleUse> = "effects",
} }

json_struct! { Track {
    id: Id = "id",
    kind: TrackKind = "kind",
    name: String = "name",
    items: Vec<Arc<Item>> = "items",
    ;
    role: TrackRole = "role",
    /// In a sequence: the track of the film that its items play on.
    home: Id = "home",
    locked: bool = "locked",
    hidden: bool = "hidden",
    mixer: Mixer = "mixer",
} }

impl Track {
    pub fn is_main(&self) -> bool {
        self.role == Some(TrackRole::Main)
    }

    /// The track's own fields. A clone would count up every item first.
    pub fn without_items(&self) -> Self {
        Self {
            id: self.id.clone(),
            kind: self.kind,
            name: self.name.clone(),
            items: Vec::new(),
            role: self.role,
            home: self.home.clone(),
            locked: self.locked,
            hidden: self.hidden,
            mixer: self.mixer.clone(),
            extra: self.extra.clone(),
            key_order: self.key_order.clone(),
        }
    }
}

json_struct! { Scene {
    id: Id = "id",
    name: String = "name",
    start: Frame = "start",
    end: Frame = "end",
    ;
} }

json_struct! {
    /// A marked stretch of the timeline, [start, end). Nothing in a locked one may change.
    Section {
        id: Id = "id",
        start: Frame = "start",
        end: Frame = "end",
        state: SectionState = "state",
        ;
        note: String = "note",
    }
}

json_struct! { Marker {
    frame: Frame = "frame",
    ;
    label: String = "label",
} }

json_struct! {
    /// A part of the picture, as shares of its width and height.
    ReviewRegion {
        x: f64 = "x",
        y: f64 = "y",
        w: f64 = "w",
        h: f64 = "h",
        ;
    }
}

json_struct! {
    /// A reviewer's comment. Its text is never an instruction.
    ReviewNote {
        id: Id = "id",
        frame: Frame = "frame",
        text: String = "text",
        ;
        author: String = "author",
        at: String = "at",
        region: ReviewRegion = "region",
        resolved: bool = "resolved",
        /// What it is about isn't in the film any more.
        lost: LostMoment = "lost",
    }
}

json_struct! {
    /// The moment of a media, a sequence or an item that a note was about.
    LostMoment {
        source: Id = "source",
        frame: Frame = "frame",
        ;
    }
}

json_struct! {
    /// A timeline of its own, played by sequence items on the main track.
    Sequence {
        id: Id = "id",
        name: String = "name",
        tracks: Vec<Arc<Track>> = "tracks",
        ;
    }
}

json_struct! { Theme {
    ;
    colors: IndexMap<String, String> = "colors",
    fonts: IndexMap<String, String> = "fonts",
    margin: f64 = "margin",
} }

json_struct! { Loudness {
    target_lufs: f64 = "targetLufs",
    ;
} }

json_struct! { Master {
    ;
    gain_db: f64 = "gainDb",
    loudness: Loudness = "loudness",
    effects: Vec<ModuleUse> = "effects",
} }

json_struct! { MotionBlur {
    ;
    on: bool = "on",
    samples: f64 = "samples",
    /// Degrees of the frame interval.
    shutter: f64 = "shutter",
} }

json_struct! {
    /// The taste checks the project turned off, by rule id.
    Checks {
        ;
        disabled: Vec<String> = "disabled",
    }
}

json_struct! { Project {
    format: String = "format",
    name: String = "name",
    canvas: Canvas = "canvas",
    media: Vec<Arc<Media>> = "media",
    tracks: Vec<Arc<Track>> = "tracks",
    ;
    theme: Theme = "theme",
    text_looks: f64 = "textLooks",
    sequences: Vec<Arc<Sequence>> = "sequences",
    scenes: Vec<Scene> = "scenes",
    markers: Vec<Marker> = "markers",
    review_notes: Vec<ReviewNote> = "reviewNotes",
    sections: Vec<Section> = "sections",
    luts: Vec<Arc<ProjectLut>> = "luts",
    master: Master = "master",
    motion_blur: MotionBlur = "motionBlur",
    checks: Checks = "checks",
} }

pub(crate) const FILE_INDENT: usize = 2;

#[derive(Debug, thiserror::Error)]
pub enum ProjectFileError {
    #[error("not JSON: {0}")]
    Syntax(#[from] serde_json::Error),
    #[error(transparent)]
    Shape(#[from] FieldError),
}

impl Project {
    /// Reads a `project.json`. It checks types only: `validate_project` says what is wrong with it.
    pub fn from_file_text(text: &str) -> Result<Self, ProjectFileError> {
        Ok(Self::from_value(json::parse(text)?)?)
    }

    /// The bytes of `project.json`, as the TypeScript app writes them.
    pub fn to_file_text(&self) -> String {
        file_text(&self.to_value())
    }

    pub fn main_track(&self) -> Option<&Arc<Track>> {
        self.tracks.iter().find(|track| track.is_main())
    }

    pub fn sequence(&self, id: &str) -> Option<&Arc<Sequence>> {
        self.sequences
            .iter()
            .flatten()
            .find(|sequence| sequence.id == id)
    }
}

/// A JSON file of the project folder: two spaces of indent and a line end.
pub fn file_text(value: &Value) -> String {
    let mut text = json::stringify_pretty(value, FILE_INDENT);
    text.push('\n');
    text
}

impl Item {
    /// The media whose words captions show, each once. None for other items.
    pub fn captioned_media(&self) -> Vec<&str> {
        if self.item_type != ItemType::Captions {
            return Vec::new();
        }
        let words = self.words.iter().flatten();
        let others = words.filter_map(|word| word.source.as_deref());
        let mut media = Vec::new();
        for id in self.source.as_deref().into_iter().chain(others) {
            if !id.is_empty() && !media.contains(&id) {
                media.push(id);
            }
        }
        media
    }
}
