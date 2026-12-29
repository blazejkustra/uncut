//! What was chosen in the Export sheet of a project is there when it is opened again.

use serde::{Deserialize, Serialize};
use uncut_protocol::{ExportCodec, ExportEncoder, ExportLoudness, ExportQuality, SubtitleFormat};

use super::choices::{Captions, Choices, Film, LANGUAGES, frame_rates, short_sides};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptExport {
    quality: ExportQuality,
    is_custom: bool,
    codec: ExportCodec,
    encoder: Option<ExportEncoder>,
    short_side: Option<f64>,
    fps: Option<f64>,
    bitrate: Option<f64>,
    alpha: bool,
    /// None is what the project asks for.
    loudness: Option<ExportLoudness>,
    captions: Captions,
    language: String,
    #[serde(default)]
    burned: Option<String>,
    #[serde(default)]
    left_out: Vec<String>,
    subtitles: Option<SubtitleFormat>,
    motion_blur: Option<bool>,
}

impl KeptExport {
    pub fn of(choices: &Choices, film: &Film) -> Self {
        let usual = Choices::new(film);
        Self {
            quality: choices.quality,
            is_custom: choices.is_custom,
            codec: choices.codec,
            encoder: choices.encoder,
            short_side: choices.short_side,
            fps: choices.fps,
            bitrate: choices.bitrate,
            alpha: choices.alpha,
            loudness: Some(choices.loudness).filter(|it| *it != usual.loudness),
            captions: choices.captions,
            language: LANGUAGES[choices.language].0.to_string(),
            burned: choices.burned.clone(),
            left_out: choices.left_out.clone(),
            subtitles: choices.subtitles,
            motion_blur: choices.motion_blur,
        }
    }

    /// Without what this film can't have.
    pub fn for_film(&self, film: &Film) -> Choices {
        let usual = Choices::new(film);
        let is_offered = |all: Vec<f64>, it: &f64| all.contains(it);
        let sides = short_sides(film.size);
        let rates = frame_rates(film.fps);
        let loudness = self.loudness.filter(|it| *it != ExportLoudness::Target);
        let language = LANGUAGES.iter().position(|(it, _)| *it == self.language);
        Choices {
            quality: self.quality,
            is_custom: self.is_custom,
            codec: self.codec,
            encoder: self.encoder,
            short_side: self.short_side.filter(|it| is_offered(sides, it)),
            fps: self.fps.filter(|it| is_offered(rates, it)),
            bitrate: self.bitrate,
            alpha: self.alpha,
            loudness: loudness.unwrap_or(usual.loudness),
            captions: self.captions,
            language: language.unwrap_or(0),
            burned: self.burned.clone(),
            left_out: self.left_out.clone(),
            subtitles: self.subtitles,
            motion_blur: self.motion_blur,
            ..usual
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_film_leaves_out_what_it_cannot_have() {
        let film = |size, fps| Film {
            name: "Film".into(),
            size,
            fps,
            end: 300.0,
            has_captions: false,
            has_graphics: false,
            has_pictures: true,
            target_lufs: -14.0,
            motion_blur: None,
            marks: None,
            selection: None,
            notes: Vec::new(),
            languages: Vec::new(),
            shown: Vec::new(),
        };
        let large = film((3840.0, 2160.0), 60.0);
        let mut chosen = Choices::new(&large);
        chosen.is_custom = true;
        chosen.codec = ExportCodec::Hevc;
        chosen.short_side = Some(1440.0);
        chosen.fps = Some(50.0);
        let kept = KeptExport::of(&chosen, &large);
        let text = serde_json::to_string(&kept).unwrap();
        let kept: KeptExport = serde_json::from_str(&text).unwrap();
        assert_eq!(kept.for_film(&large), chosen);
        let small = kept.for_film(&film((1920.0, 1080.0), 30.0));
        assert_eq!((small.short_side, small.fps), (None, None));
        assert_eq!(small.codec, ExportCodec::Hevc);
    }
}
