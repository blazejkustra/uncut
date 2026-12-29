//! What is chosen in the Export sheet, and what it means for the file. The sizes, rates and
//! bitrates are those of the reference app's `packages/core/src/export.ts`.

use serde::{Deserialize, Serialize};
use uncut_core::interchange::TimelineFormat;
use uncut_model::{Item, ItemType, Project};
use uncut_protocol::{
    Export, ExportCodec, ExportEncoder, ExportLoudness, ExportQuality, ExportRange,
    ExportSubtitles, ExportVideo, SubtitleFormat,
};

use super::languages::FilmLanguage;
use crate::number::lufs;

pub const LANGUAGES: [(&str, &str); 21] = [
    ("en", "English"),
    ("pl", "Polish"),
    ("de", "German"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("sv", "Swedish"),
    ("no", "Norwegian"),
    ("da", "Danish"),
    ("fi", "Finnish"),
    ("cs", "Czech"),
    ("uk", "Ukrainian"),
    ("ru", "Russian"),
    ("tr", "Turkish"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("zh", "Chinese"),
    ("hi", "Hindi"),
    ("ar", "Arabic"),
];

pub const CODECS: [(ExportCodec, &str); 5] = [
    (ExportCodec::H264, "H.264"),
    (ExportCodec::Hevc, "HEVC"),
    (ExportCodec::Prores422, "ProRes 422"),
    (ExportCodec::Prores422hq, "ProRes 422 HQ"),
    (ExportCodec::Prores4444, "ProRes 4444"),
];

pub const QUALITIES: [(ExportQuality, &str, &str); 3] = [
    (ExportQuality::Draft, "Draft", "For a quick look"),
    (ExportQuality::Standard, "Standard", "For sharing anywhere"),
    (ExportQuality::High, "High", "The best copy"),
];

pub const DEFAULT_LUFS: f64 = -14.0;
/// How much larger a video gets as the text of a page.
const AS_TEXT: f64 = 4.0 / 3.0;
/// AAC of the sound, in megabits a second.
const SOUND_MBPS: f64 = 0.256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeKind {
    All,
    Marks,
    Selection,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Captions {
    BurnedIn,
    None,
    Track,
}

pub type Span = (f64, f64);

/// What the sheet needs to know about the project.
#[derive(Clone, Debug, PartialEq)]
pub struct Film {
    pub name: String,
    pub size: (f64, f64),
    pub fps: f64,
    pub end: f64,
    pub has_captions: bool,
    pub has_graphics: bool,
    /// Without any, nearly all of the file is sound.
    pub has_pictures: bool,
    pub target_lufs: f64,
    pub motion_blur: Option<bool>,
    /// The marks, where one that is missing is the start or the end.
    pub marks: Option<Span>,
    pub selection: Option<Span>,
    /// Worth knowing before the export.
    pub notes: Vec<String>,
    /// Those of the captions, once something is translated.
    pub languages: Vec<FilmLanguage>,
    /// The keys of those in the picture.
    pub shown: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub quality: ExportQuality,
    /// The settings from the codec to `alpha` count only then.
    pub is_custom: bool,
    pub codec: ExportCodec,
    pub encoder: Option<ExportEncoder>,
    pub short_side: Option<f64>,
    pub fps: Option<f64>,
    pub bitrate: Option<f64>,
    pub alpha: bool,
    pub loudness: ExportLoudness,
    pub captions: Captions,
    /// A place in `LANGUAGES`, for captions without a translation.
    pub language: usize,
    /// The language in the picture. None is what the film shows.
    pub burned: Option<String>,
    /// Languages without a file or track.
    pub left_out: Vec<String>,
    pub subtitles: Option<SubtitleFormat>,
    /// Written by itself, never with the video.
    pub timeline: Option<TimelineFormat>,
    pub motion_blur: Option<bool>,
    pub review: bool,
    pub range: RangeKind,
    pub custom: Span,
}

pub fn is_prores(codec: ExportCodec) -> bool {
    !matches!(codec, ExportCodec::H264 | ExportCodec::Hevc)
}

pub fn codec_name(codec: ExportCodec) -> &'static str {
    let named = CODECS.iter().find(|(it, _)| *it == codec);
    named.map_or("", |(_, name)| name)
}

pub fn quality_name(quality: ExportQuality) -> &'static str {
    let named = QUALITIES.iter().find(|(it, ..)| *it == quality);
    named.map_or("", |(_, name, _)| name)
}

fn extension(codec: ExportCodec) -> &'static str {
    if is_prores(codec) { "mov" } else { "mp4" }
}

/// Never larger than the canvas, and always even.
pub fn output_size(
    canvas: (f64, f64),
    quality: ExportQuality,
    short_side: Option<f64>,
) -> (f64, f64) {
    let short = canvas.0.min(canvas.1);
    let target = short_side.unwrap_or(match quality {
        ExportQuality::Draft => 720.0,
        ExportQuality::Standard => 1080.0,
        ExportQuality::High => short,
    });
    let scale = (target / short).min(1.0);
    let even = |side: f64| ((side * scale / 2.0).round() * 2.0).max(2.0);
    (even(canvas.0), even(canvas.1))
}

fn bits_per_pixel(quality: ExportQuality, codec: ExportCodec) -> f64 {
    let of = |draft, standard, high| match quality {
        ExportQuality::Draft => draft,
        ExportQuality::Standard => standard,
        ExportQuality::High => high,
    };
    match codec {
        ExportCodec::H264 => of(0.06, 0.1, 0.16),
        ExportCodec::Hevc => of(0.04, 0.06, 0.1),
        ExportCodec::Prores422 => 2.4,
        ExportCodec::Prores422hq => 3.5,
        ExportCodec::Prores4444 => 5.3,
    }
}

pub fn preset_bitrate(
    quality: ExportQuality,
    codec: ExportCodec,
    size: (f64, f64),
    fps: f64,
) -> f64 {
    let bits = size.0 * size.1 * fps * bits_per_pixel(quality, codec);
    ((bits / 1e5).round() / 10.0).max(1.0)
}

/// The canvas's shorter side and the usual ones under it.
pub fn short_sides(canvas: (f64, f64)) -> Vec<f64> {
    let short = canvas.0.min(canvas.1);
    let lower = [2160.0, 1440.0, 1080.0, 720.0, 480.0].into_iter();
    std::iter::once(short)
        .chain(lower.filter(|side| *side < short))
        .collect()
}

/// The project's rate and the usual ones under it.
pub fn frame_rates(fps: f64) -> Vec<f64> {
    let lower = [60.0, 50.0, 30.0, 25.0, 24.0].into_iter();
    std::iter::once(fps)
        .chain(lower.filter(|rate| *rate < fps - 0.01))
        .collect()
}

/// The software encoder makes smaller files, which is what High is for.
pub fn usual_encoder(quality: ExportQuality) -> ExportEncoder {
    match quality {
        ExportQuality::High => ExportEncoder::Software,
        _ => ExportEncoder::Hardware,
    }
}

pub fn rate_words(fps: f64) -> String {
    format!("{} fps", (fps * 1000.0).round() / 1000.0)
}

fn preset_loudness(target: f64) -> ExportLoudness {
    match target {
        -14.0 => ExportLoudness::Normal,
        -16.0 => ExportLoudness::Quiet,
        -23.0 => ExportLoudness::Broadcast,
        _ => ExportLoudness::Target,
    }
}

/// The project's own target is a choice of its own only when it isn't one of the usual ones.
pub fn loudnesses(film: &Film) -> Vec<(ExportLoudness, String)> {
    let mut all = vec![
        (ExportLoudness::Normal, format!("Normal, {}", lufs(-14.0))),
        (ExportLoudness::Quiet, format!("Quieter, {}", lufs(-16.0))),
        (
            ExportLoudness::Broadcast,
            format!("Broadcast, {}", lufs(-23.0)),
        ),
    ];
    if preset_loudness(film.target_lufs) == ExportLoudness::Target {
        let own = format!("Project's own, {}", lufs(film.target_lufs));
        all.push((ExportLoudness::Target, own));
    }
    all.push((ExportLoudness::Off, "As mixed".to_string()));
    all
}

/// "6 MB", "1.4 GB".
pub fn size_words(megabytes: f64) -> String {
    match megabytes {
        it if it >= 1000.0 => format!("{:.1} GB", it / 1000.0),
        it if it >= 10.0 => format!("{} MB", it.round()),
        it => format!("{:.1} MB", it.max(0.1)),
    }
}

/// A name the Finder takes, without the ending of a film.
pub fn clean_name(name: &str) -> String {
    let name = name.trim().replace(['/', ':'], "-");
    let lower = name.to_lowercase();
    match lower.ends_with(".mp4") || lower.ends_with(".mov") {
        true => name[..name.len() - 4].trim_end().to_string(),
        false => name,
    }
}

impl Film {
    pub fn seconds(&self, (from, to): Span) -> f64 {
        (to - from).max(0.0) / self.fps
    }
}

impl Choices {
    pub fn new(film: &Film) -> Self {
        Self {
            quality: ExportQuality::Standard,
            is_custom: false,
            codec: ExportCodec::H264,
            encoder: None,
            short_side: None,
            fps: None,
            bitrate: None,
            alpha: false,
            loudness: preset_loudness(film.target_lufs),
            captions: Captions::BurnedIn,
            language: 0,
            burned: None,
            left_out: Vec::new(),
            subtitles: None,
            timeline: None,
            motion_blur: None,
            review: false,
            range: RangeKind::All,
            custom: film.marks.unwrap_or((0.0, film.end)),
        }
    }

    /// One of the qualities, with what counts for all of them.
    pub fn preset(&self, quality: ExportQuality) -> Self {
        Self {
            quality,
            is_custom: false,
            ..self.clone()
        }
    }

    /// A review page always holds H.264, which every browser plays.
    pub fn codec(&self) -> ExportCodec {
        match self.is_custom && !self.review {
            true => self.codec,
            false => ExportCodec::H264,
        }
    }

    /// Of the file. A review page is one HTML file with the video in it.
    pub fn ending(&self) -> &'static str {
        match self.review {
            true => "html",
            false => extension(self.codec()),
        }
    }

    pub fn encoder(&self) -> ExportEncoder {
        let own = self.encoder.filter(|_| self.is_custom);
        own.unwrap_or(usual_encoder(self.quality))
    }

    pub fn is_transparent(&self) -> bool {
        self.alpha && self.codec() == ExportCodec::Prores4444
    }

    pub fn size(&self, film: &Film) -> (f64, f64) {
        let side = self.short_side.filter(|_| self.is_custom);
        output_size(film.size, self.quality, side)
    }

    pub fn fps(&self, film: &Film) -> f64 {
        self.fps.filter(|_| self.is_custom).unwrap_or(film.fps)
    }

    fn own_bitrate(&self) -> Option<f64> {
        let counts = self.is_custom && !is_prores(self.codec());
        self.bitrate.filter(|_| counts)
    }

    pub fn has_motion_blur(&self, film: &Film) -> bool {
        let usual = film
            .motion_blur
            .unwrap_or(self.quality != ExportQuality::Draft);
        self.motion_blur.unwrap_or(usual)
    }

    /// Marks and a selection can go away while the sheet is open: then it is the whole timeline.
    pub fn span(&self, film: &Film) -> (RangeKind, Span) {
        let found = match self.range {
            RangeKind::All => None,
            RangeKind::Marks => film.marks,
            RangeKind::Selection => film.selection,
            RangeKind::Custom => Some((self.custom.0, self.custom.1.min(film.end))),
        };
        match found {
            Some(span) => (self.range, span),
            None => (RangeKind::All, (0.0, film.end)),
        }
    }

    /// Of the file, where the video and its sound take `video`.
    pub fn with_page(&self, video: f64) -> f64 {
        match self.review {
            true => video * AS_TEXT,
            false => video,
        }
    }

    /// Doesn't know what is in the picture.
    pub fn guessed_megabytes(&self, film: &Film) -> f64 {
        let bitrate = self.own_bitrate().unwrap_or_else(|| {
            let whole = preset_bitrate(self.quality, self.codec(), self.size(film), self.fps(film));
            let is_empty = !film.has_pictures && !is_prores(self.codec());
            if is_empty { 0.0 } else { whole }
        });
        (bitrate + SOUND_MBPS) * film.seconds(self.span(film).1) / 8.0
    }

    /// The export that tells how large the file becomes. None with a bitrate of its own, which
    /// tells it already.
    pub fn sample(&self, film: &Film) -> Option<Export> {
        self.own_bitrate().is_none().then(|| Export {
            loudness: ExportLoudness::Off,
            target_lufs: None,
            subtitles: None,
            review: None,
            ..self.request(film, String::new(), false)
        })
    }

    /// What will be written, in one sentence.
    pub fn sentence(&self, film: &Film, megabytes: Option<f64>) -> String {
        let weight = megabytes.map_or_else(
            || "Its size isn't known yet".to_string(),
            |megabytes| format!("About {}", size_words(megabytes)),
        );
        let (width, height) = self.size(film);
        let clear = if self.is_transparent() {
            ", transparent"
        } else {
            ""
        };
        if self.review {
            return format!("A web page with the video in it, {width}×{height}. {weight}.");
        }
        format!(
            "{width}×{height}, {}, {}{clear}. {weight}.",
            rate_words(self.fps(film)),
            codec_name(self.codec()),
        )
    }

    /// What someone may want to know before exporting, the most important first.
    pub fn notes(&self, film: &Film) -> Vec<String> {
        let mut notes = Vec::new();
        let (kind, _) = self.span(film);
        if kind != self.range {
            notes.push(match self.range {
                RangeKind::Marks => "In and Out are gone, so this is the whole timeline.".into(),
                _ => "Nothing is selected, so this is the whole timeline.".into(),
            });
        }
        let has_none = self.captions == Captions::None && self.subtitles.is_none();
        if film.has_captions && has_none {
            notes.push("The video will have no captions.".into());
        }
        notes.extend(self.language_notes(film));
        notes.extend(film.notes.iter().cloned());
        notes
    }

    fn video(&self, film: &Film) -> Option<ExportVideo> {
        if !self.is_custom {
            return None;
        }
        let codec = Some(self.codec()).filter(|it| *it != ExportCodec::H264);
        let counts = !is_prores(self.codec());
        let video = ExportVideo {
            codec,
            encoder: self.encoder.filter(|_| counts),
            bitrate_mbps: self.own_bitrate(),
            short_side: self.short_side,
            fps: self.fps.filter(|fps| *fps != film.fps),
            alpha: self.is_transparent().then_some(true),
        };
        (video != ExportVideo::default()).then_some(video)
    }

    pub fn request(&self, film: &Film, output: String, overwrite: bool) -> Export {
        let has_track = self.captions == Captions::Track;
        let has_subtitles = film.has_captions && (has_track || self.subtitles.is_some());
        let is_burned = self.captions == Captions::BurnedIn;
        let written = self.written_languages(film).into_iter();
        let written: Vec<_> = written.map(|language| language.key.clone()).collect();
        let is_plain = written.is_empty();
        let (kind, (from, to)) = self.span(film);
        Export {
            output,
            quality: self.quality,
            loudness: self.loudness,
            target_lufs: (self.loudness == ExportLoudness::Target).then_some(film.target_lufs),
            overwrite: overwrite.then_some(true),
            subtitles: has_subtitles.then(|| ExportSubtitles {
                file: self.subtitles,
                track: has_track.then_some(true),
                language: (has_track && is_plain).then(|| LANGUAGES[self.language].0.to_string()),
                languages: (!is_plain).then_some(written),
            }),
            burn_captions: (film.has_captions && !is_burned).then_some(false),
            caption_languages: self
                .burned_language(film)
                .filter(|_| is_burned)
                .map(|language| vec![language.to_string()]),
            range: (kind != RangeKind::All).then(|| ExportRange {
                from: from.round(),
                to: to.round(),
            }),
            video: self.video(film),
            motion_blur: film.has_graphics.then(|| self.has_motion_blur(film)),
            review: self.review.then_some(true),
        }
    }
}

/// Captions with words in them, or titles on a track of imported subtitles.
pub fn has_captions(project: &Project, has_words: impl Fn(&Item) -> bool) -> bool {
    project.tracks.iter().any(|track| {
        let is_subtitles = track.name.starts_with("Subtitles");
        let counts = |item: &Item| match item.item_type {
            ItemType::Captions => has_words(item),
            ItemType::Text => is_subtitles,
            _ => false,
        };
        track.hidden != Some(true) && track.items.iter().any(|item| counts(item))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn film() -> Film {
        Film {
            name: "Film".into(),
            size: (3840.0, 2160.0),
            fps: 30.0,
            end: 600.0,
            has_captions: true,
            has_graphics: true,
            has_pictures: true,
            target_lufs: DEFAULT_LUFS,
            motion_blur: None,
            marks: Some((30.0, 90.0)),
            selection: None,
            notes: Vec::new(),
            languages: Vec::new(),
            shown: Vec::new(),
        }
    }

    fn wire(choices: &Choices) -> serde_json::Value {
        serde_json::to_value(choices.request(&film(), "/m/Film.mp4".into(), false)).unwrap()
    }

    #[test]
    fn a_plain_export_asks_for_no_more_than_the_preset() {
        let plain = Choices::new(&film());
        assert_eq!(
            wire(&plain),
            json!({ "output": "/m/Film.mp4", "quality": "standard", "loudness": "normal",
                    "motionBlur": true })
        );
        assert_eq!(
            plain.sentence(&film(), Some(plain.guessed_megabytes(&film()))),
            "1920×1080, 30 fps, H.264. About 16 MB."
        );
        let only_sound = Film {
            has_pictures: false,
            ..film()
        };
        assert_eq!(plain.guessed_megabytes(&only_sound), 0.64);
    }

    #[test]
    fn custom_settings_count_only_when_custom_is_chosen() {
        let mut choices = Choices {
            quality: ExportQuality::High,
            is_custom: true,
            codec: ExportCodec::Prores4444,
            encoder: Some(ExportEncoder::Hardware),
            short_side: Some(1080.0),
            fps: Some(24.0),
            bitrate: Some(40.0),
            alpha: true,
            ..Choices::new(&film())
        };
        assert_eq!(
            wire(&choices)["video"],
            json!({ "codec": "prores4444", "shortSide": 1080.0, "fps": 24.0, "alpha": true })
        );
        choices.codec = ExportCodec::Hevc;
        assert_eq!(
            wire(&choices)["video"],
            json!({ "codec": "hevc", "encoder": "hardware", "bitrateMbps": 40.0,
                    "shortSide": 1080.0, "fps": 24.0 })
        );
        choices.review = true;
        assert_eq!(choices.codec(), ExportCodec::H264);
        choices.is_custom = false;
        assert!(wire(&choices).get("video").is_none());
        assert_eq!(choices.size(&film()), (3840.0, 2160.0));
    }

    #[test]
    fn captions_go_into_the_picture_a_track_or_a_file() {
        let mut choices = Choices::new(&film());
        choices.captions = Captions::Track;
        choices.language = 1;
        choices.subtitles = Some(SubtitleFormat::Vtt);
        let asked = wire(&choices);
        assert_eq!(
            asked["subtitles"],
            json!({ "file": "vtt", "track": true, "language": "pl" })
        );
        assert_eq!(asked["burnCaptions"], json!(false));
        choices.captions = Captions::None;
        choices.subtitles = None;
        assert_eq!(choices.notes(&film()), ["The video will have no captions."]);
    }

    #[test]
    fn translated_captions_go_out_in_every_language_that_is_wanted() {
        let language = |key: &str, name: &str, open| FilmLanguage {
            key: key.into(),
            name: name.into(),
            code: Some(key.into()),
            open,
        };
        let film = Film {
            languages: vec![
                language("spoken", "Polish", 0),
                language("de", "German", 2),
                language("en", "English", 0),
            ],
            shown: vec!["en".into()],
            ..film()
        };
        let mut choices = Choices::new(&film);
        choices.burned = Some("de".into());
        choices.subtitles = Some(SubtitleFormat::Srt);
        let asked = |choices: &Choices| choices.request(&film, "/m/Film.mp4".into(), false);
        let first = asked(&choices);
        assert_eq!(first.caption_languages, Some(vec!["de".to_string()]));
        let languages = first.subtitles.unwrap().languages.unwrap();
        assert_eq!(languages, ["spoken", "de", "en"]);
        let old = "2 cards of the German captions aren't up to date.";
        assert_eq!(choices.notes(&film), [old]);

        choices.captions = Captions::Track;
        choices.left_out = vec!["de".into()];
        let second = asked(&choices);
        assert_eq!(second.caption_languages, None);
        let subtitles = second.subtitles.unwrap();
        assert_eq!(subtitles.language, None);
        assert_eq!(subtitles.languages.unwrap(), ["spoken", "en"]);
        assert!(choices.notes(&film).is_empty());
    }

    #[test]
    fn a_range_that_went_away_is_the_whole_timeline_and_says_so() {
        let mut choices = Choices::new(&film());
        choices.range = RangeKind::Marks;
        assert_eq!(wire(&choices)["range"], json!({ "from": 30.0, "to": 90.0 }));
        choices.range = RangeKind::Selection;
        assert_eq!(choices.span(&film()), (RangeKind::All, (0.0, 600.0)));
        assert!(wire(&choices).get("range").is_none());
        assert_eq!(choices.notes(&film()).len(), 1);
    }

    #[test]
    fn an_unusual_target_is_a_choice_of_its_own() {
        let own = Film {
            target_lufs: -18.5,
            ..film()
        };
        assert_eq!(Choices::new(&own).loudness, ExportLoudness::Target);
        let words: Vec<_> = loudnesses(&own).into_iter().map(|it| it.1).collect();
        assert_eq!(words[3], "Project's own, \u{2212}18.5 LUFS");
        assert_eq!(loudnesses(&film()).len(), 4);
    }

    #[test]
    fn sizes_and_names_are_what_the_mac_expects() {
        let canvas = (1080.0, 1921.0);
        assert_eq!(
            output_size(canvas, ExportQuality::Draft, None),
            (720.0, 1280.0)
        );
        assert_eq!(
            output_size(canvas, ExportQuality::High, None),
            (1080.0, 1922.0)
        );
        assert_eq!(size_words(6.04), "6.0 MB");
        assert_eq!(size_words(1420.0), "1.4 GB");
        assert_eq!(clean_name(" Day 4/5: end.MP4 "), "Day 4-5- end");
        assert_eq!(frame_rates(29.97), [29.97, 25.0, 24.0]);
        assert_eq!(short_sides((1920.0, 1080.0)), [1080.0, 720.0, 480.0]);
    }
}
