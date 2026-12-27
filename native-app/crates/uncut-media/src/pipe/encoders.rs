//! Encoders through ffmpeg: what the user's own one can make, and with which arguments.

use std::collections::HashSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use super::sink::PipeSink;
use crate::tools::{Limits, Tools, run};
use crate::{
    Codec, EncodeSettings, Encoder, Encoders, FrameSink, MediaError, PixelLayout, Quality,
};

const LIST_LIMIT: Limits = Limits {
    time: Duration::from_secs(20),
    bytes: 4 * 1024 * 1024,
    drain: Duration::from_millis(200),
};
/// Cores that are left to everybody else.
const SPARE_CORES: usize = 2;

/// Software encoders of the ffmpeg in `tools`, or of another one on this system: the one that
/// comes with the app has neither libx264 nor libx265.
pub fn pipe_encoders(tools: &Tools) -> Arc<dyn Encoders> {
    Arc::new(PipeEncoders {
        tools: tools.clone(),
        known: OnceLock::new(),
    })
}

/// The first ffmpeg on this system that has libx264.
pub(crate) fn with_libx264(tools: &Tools) -> Option<Tools> {
    let mut every = tools.every_ffmpeg().into_iter();
    let found = every.find(|ffmpeg| names_of_encoders(ffmpeg).contains(library_of(Codec::H264)));
    found.map(|ffmpeg| Tools::new(Some(ffmpeg), None))
}

struct PipeEncoders {
    tools: Tools,
    known: OnceLock<Vec<(Codec, PathBuf)>>,
}

impl PipeEncoders {
    fn known(&self) -> &[(Codec, PathBuf)] {
        if let Some(known) = self.known.get() {
            return known;
        }
        let candidates = self.tools.every_ffmpeg();
        if candidates.is_empty() {
            return &[];
        }
        self.known.get_or_init(|| look(&candidates))
    }
}

fn look(candidates: &[PathBuf]) -> Vec<(Codec, PathBuf)> {
    let mut found: Vec<(Codec, PathBuf)> = Vec::new();
    for ffmpeg in candidates {
        let names = names_of_encoders(ffmpeg);
        for codec in Codec::ALL {
            let is_known = found.iter().any(|(known, _)| *known == codec);
            if !is_known && names.contains(library_of(codec)) && names.contains(sound_of(codec)) {
                found.push((codec, ffmpeg.clone()));
            }
        }
    }
    found
}

impl Encoders for PipeEncoders {
    fn available(&self) -> Vec<(Codec, Encoder)> {
        let known = self.known().iter();
        known
            .map(|(codec, _)| (*codec, Encoder::Software))
            .collect()
    }

    fn open(&self, settings: &EncodeSettings) -> Result<Box<dyn FrameSink>, MediaError> {
        let known = self
            .known()
            .iter()
            .find(|(codec, _)| *codec == settings.codec);
        let (_, ffmpeg) = known
            .filter(|_| settings.encoder == Encoder::Software)
            .ok_or_else(|| {
                let library = library_of(settings.codec);
                MediaError::unsupported(format!("this ffmpeg has no {library}"))
            })?;
        let sink = PipeSink::start(
            ffmpeg,
            settings,
            layout_for(settings.codec),
            &arguments(settings),
        )?;
        Ok(Box::new(sink))
    }
}

fn names_of_encoders(ffmpeg: &Path) -> HashSet<String> {
    let command = Tools::new(Some(ffmpeg.to_path_buf()), None).ffmpeg_list("-encoders");
    let listed = command
        .ok()
        .and_then(|command| run(command, &LIST_LIMIT).success());
    let listed = String::from_utf8_lossy(&listed.unwrap_or_default()).into_owned();
    let name = |line: &str| line.split_whitespace().nth(1).map(str::to_owned);
    listed.lines().filter_map(name).collect()
}

fn library_of(codec: Codec) -> &'static str {
    match codec {
        Codec::H264 => "libx264",
        Codec::Hevc => "libx265",
        Codec::ProRes422 | Codec::ProRes422Hq | Codec::ProRes4444 => "prores_ks",
    }
}

fn sound_of(codec: Codec) -> &'static str {
    if codec.is_prores() {
        "pcm_s24le"
    } else {
        "aac"
    }
}

/// ProRes keeps more colour than 4:2:0 has, so it gets the picture before that is taken away.
fn layout_for(codec: Codec) -> PixelLayout {
    if codec.is_prores() {
        PixelLayout::Rgba16Float
    } else {
        PixelLayout::I420
    }
}

/// Everything between the inputs and the path of the output.
fn arguments(settings: &EncodeSettings) -> Vec<OsString> {
    let mut arguments = picture_arguments(settings);
    arguments.extend(words(
        "-colorspace bt709 -color_primaries bt709 -color_trc bt709",
    ));
    arguments.extend(words("-color_range tv -fps_mode passthrough"));
    if settings.sound {
        arguments.extend(sound_arguments(settings));
    }
    let container = if settings.codec.is_prores() {
        "-movflags +faststart+write_colr -f mov"
    } else {
        "-movflags +faststart -f mp4"
    };
    arguments.extend(words(container));
    arguments
}

fn picture_arguments(settings: &EncodeSettings) -> Vec<OsString> {
    let preset = match settings.quality {
        Quality::Draft => "veryfast",
        Quality::Standard | Quality::High => "medium",
    };
    let bitrate = settings.bitrate;
    let mut arguments = match settings.codec {
        Codec::H264 => {
            let rate = bitrate.map_or_else(
                || format!("-crf {}", constant_rate_factor(settings.quality)),
                |bits| format!("-b:v {bits}"),
            );
            words(&format!(
                "-c:v libx264 -preset {preset} {rate} -tag:v avc1 {}",
                colour_tags("h264")
            ))
        }
        Codec::Hevc => {
            let bits = bitrate.unwrap_or_else(|| settings.usual_bitrate());
            words(&format!(
                "-c:v libx265 -preset {preset} -b:v {bits} -tag:v hvc1 {}",
                colour_tags("hevc")
            ))
        }
        Codec::ProRes422 => prores("standard", "yuv422p10le"),
        Codec::ProRes422Hq => prores("hq", "yuv422p10le"),
        Codec::ProRes4444 if settings.alpha => prores("4444", "yuva444p10le"),
        Codec::ProRes4444 => prores("4444", "yuv444p10le"),
    };
    if !settings.codec.is_prores() {
        arguments.extend(words("-pix_fmt yuv420p"));
    }
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = threads.saturating_sub(SPARE_CORES).max(1);
    arguments.extend(words(&format!("-threads:v {threads}")));
    arguments
}

fn constant_rate_factor(quality: Quality) -> u32 {
    match quality {
        Quality::Draft => 26,
        Quality::Standard => 20,
        Quality::High => 17,
    }
}

/// The encoders don't write all the tags they are given, this filter does.
fn colour_tags(codec: &str) -> String {
    format!(
        "-bsf:v {codec}_metadata=colour_primaries=1:transfer_characteristics=1:\
         matrix_coefficients=1:video_full_range_flag=0"
    )
}

fn prores(profile: &str, format: &str) -> Vec<OsString> {
    words(&format!(
        "-vf scale=out_color_matrix=bt709:out_range=tv:flags=bicubic+accurate_rnd+full_chroma_int,\
         format={format},\
         setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv \
         -c:v prores_ks -profile:v {profile} -vendor apl0"
    ))
}

fn sound_arguments(settings: &EncodeSettings) -> Vec<OsString> {
    if settings.codec.is_prores() {
        return words("-c:a pcm_s24le");
    }
    words(&format!("-c:a aac -b:a {}", settings.sound_bitrate()))
}

fn words(text: &str) -> Vec<OsString> {
    text.split_whitespace().map(OsString::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rate;

    fn text(settings: &EncodeSettings) -> String {
        let arguments = arguments(settings);
        let arguments: Vec<_> = arguments
            .iter()
            .map(|word| word.to_string_lossy())
            .collect();
        arguments.join(" ")
    }

    fn settings(codec: Codec, quality: Quality) -> EncodeSettings {
        EncodeSettings {
            path: "/tmp/a.mp4".into(),
            size: (1920, 1080),
            rate: Rate { num: 30, den: 1 },
            codec,
            encoder: Encoder::Software,
            quality,
            bitrate: None,
            alpha: false,
            sound: true,
        }
    }

    #[test]
    fn every_quality_has_the_settings_of_the_typescript_app() {
        let high = text(&settings(Codec::H264, Quality::High));
        assert!(high.contains("-c:v libx264 -preset medium -crf 17 -tag:v avc1"));
        assert!(high.contains("-c:a aac -b:a 192000 -movflags +faststart -f mp4"));
        let draft = text(&settings(Codec::H264, Quality::Draft));
        assert!(draft.contains("-preset veryfast -crf 26") && draft.contains("-b:a 128000"));
        let hevc = text(&settings(Codec::Hevc, Quality::Standard));
        assert!(hevc.contains("-c:v libx265 -preset medium -b:v 3700000 -tag:v hvc1"));
        let own = EncodeSettings {
            bitrate: Some(12_500_000),
            ..settings(Codec::H264, Quality::High)
        };
        assert!(text(&own).contains("-preset medium -b:v 12500000"));
    }

    #[test]
    fn prores_keeps_its_colour_and_sound() {
        let hq = text(&settings(Codec::ProRes422Hq, Quality::High));
        assert!(hq.contains("format=yuv422p10le,setparams=colorspace=bt709:color_primaries=bt709"));
        assert!(hq.contains("-c:v prores_ks -profile:v hq -vendor apl0"));
        assert!(hq.contains("-c:a pcm_s24le -movflags +faststart+write_colr -f mov"));
        let see_through = EncodeSettings {
            alpha: true,
            ..settings(Codec::ProRes4444, Quality::High)
        };
        assert!(text(&see_through).contains("format=yuva444p10le"));
    }

    #[test]
    fn a_missing_encoder_is_refused_by_its_name() {
        let encoders = pipe_encoders(&Tools::default());
        assert!(encoders.available().is_empty() || Tools::from_environment().ffmpeg().is_ok());
        let hardware = EncodeSettings {
            encoder: Encoder::Hardware,
            ..settings(Codec::H264, Quality::High)
        };
        let error = encoders
            .open(&hardware)
            .err()
            .map(|error| error.to_string());
        assert_eq!(error.as_deref(), Some("this ffmpeg has no libx264"));
    }
}
