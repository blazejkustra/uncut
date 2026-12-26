//! ffprobe's answers in the shape of a probe, for formats the headers module can't read, and the
//! colour of every video.

use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;
use uncut_compat::{json, number};
use uncut_model::MediaColour;

use crate::MediaKind;
use crate::probe::{Probe, Via, image_input};
use crate::tools::{Input, Limits, Tools, run};

const TIME_LIMIT: Duration = Duration::from_secs(15);
const MAX_STREAMS_TEXT: usize = 1024 * 1024;
const MAX_COLOUR_TEXT: usize = 64 * 1024;
const COLOUR_ENTRIES: &str =
    "stream=color_transfer,color_primaries,color_space,bits_per_raw_sample,pix_fmt";
const IMAGE_FORMATS: [&str; 7] = [
    "png_pipe",
    "jpeg_pipe",
    "image2",
    "webp_pipe",
    "gif",
    "tiff_pipe",
    "bmp_pipe",
];

/// Everything ffprobe says about a file's streams, or nothing when it can't.
pub fn streams(tools: &Tools, path: &Path) -> Option<Value> {
    let input = image_input(path);
    let options = ["-print_format", "json", "-show_streams", "-show_format"];
    ask(tools, &options, input, MAX_STREAMS_TEXT)
}

/// The colour tags of a file's first video stream.
pub fn stream_colour(tools: &Tools, path: &Path) -> Option<MediaColour> {
    let options = [
        "-select_streams",
        "v:0",
        "-show_entries",
        COLOUR_ENTRIES,
        "-of",
        "json",
    ];
    let answer = ask(tools, &options, Input::new(path), MAX_COLOUR_TEXT)?;
    colour_of_stream(answer["streams"].get(0)?)
}

fn ask(tools: &Tools, options: &[&str], input: Input, max_bytes: usize) -> Option<Value> {
    let command = tools.ffprobe_reading(options, input).ok()?;
    let output = run(command, &Limits::new(TIME_LIMIT, max_bytes)).success()?;
    serde_json::from_slice(&output).ok()
}

pub fn probe(tools: &Tools, path: &Path) -> Option<Probe> {
    describe(&streams(tools, path)?)
}

fn describe(answer: &Value) -> Option<Probe> {
    let format = &answer["format"];
    let format_names = format["format_name"].as_str().unwrap_or("unknown");
    let is_image = IMAGE_FORMATS.iter().any(|name| format_names.contains(name));
    let picture = main_picture(answer);
    let sound = of_type(answer, "audio").next();
    let kind = match (picture, sound) {
        (None, None) => return None,
        _ if is_image => MediaKind::Image,
        (Some(_), _) => MediaKind::Video,
        (None, Some(_)) => MediaKind::Audio,
    };
    let container = format_names.split(',').next().unwrap_or_default();
    let mut probe = Probe::new(kind, container, Via::Ffprobe);
    probe.has_audio = sound.is_some();
    probe.audio_codec = sound.map(|sound| json::to_text(&sound["codec_name"]));
    if let Some(picture) = picture {
        probe.width = whole(&picture["width"]);
        probe.height = whole(&picture["height"]);
        probe.video_codec = Some(json::to_text(&picture["codec_name"]));
    }
    if is_image {
        return Some(probe);
    }
    let lengths = [Some(format), picture, sound];
    let length = lengths
        .into_iter()
        .flatten()
        .find_map(|part| part.get("duration"));
    probe.duration_seconds = length
        .map(json::to_number)
        .filter(|length| length.is_finite());
    if let Some(picture) = picture {
        if let Some((numerator, denominator)) = rate(&picture["r_frame_rate"]) {
            probe.set_rate(numerator, denominator);
        }
        probe.colour = colour_of_stream(picture);
    }
    Some(probe)
}

/// The largest picture that isn't the cover of a song.
pub fn main_picture(answer: &Value) -> Option<&Value> {
    let area = |stream: &Value| {
        let side = |key: &str| stream[key].as_u64().unwrap_or(0);
        side("width").saturating_mul(side("height"))
    };
    let mut best: Option<&Value> = None;
    for stream in of_type(answer, "video").filter(|stream| !is_cover(stream)) {
        if best.is_none_or(|best| area(stream) > area(best)) {
            best = Some(stream);
        }
    }
    best
}

pub fn of_type<'a>(answer: &'a Value, kind: &'static str) -> impl Iterator<Item = &'a Value> {
    let streams = answer["streams"].as_array().into_iter().flatten();
    streams.filter(move |stream| stream["codec_type"] == kind)
}

fn is_cover(stream: &Value) -> bool {
    json::is_truthy(&stream["disposition"]["attached_pic"])
}

fn whole(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|value| value.try_into().ok())
}

fn rate(value: &Value) -> Option<(u64, u64)> {
    let (numerator, denominator) = value.as_str()?.split_once('/')?;
    let rate = (numerator.parse().ok()?, denominator.parse().ok()?);
    (rate.0 != 0 && rate.1 != 0).then_some(rate)
}

/// The brightest nits of the display a film was made on, out of its container or its first picture.
pub fn mastering_peak(tools: &Tools, path: &Path, stream: &Value) -> Option<f32> {
    peak_of_display(stream).or_else(|| {
        let first = first_pictures(tools, path, stream["index"].as_u64()?)?;
        ["frames", "packets_and_frames"]
            .into_iter()
            .filter_map(|key| first[key].as_array())
            .flatten()
            .find_map(peak_of_display)
    })
}

fn first_pictures(tools: &Tools, path: &Path, stream: u64) -> Option<Value> {
    let stream = stream.to_string();
    let which = ["-select_streams", &stream, "-read_intervals", "%+#1"];
    let what = ["-show_entries", "frame=side_data", "-of", "json"];
    let options = [which, what].concat();
    ask(tools, &options, Input::new(path), MAX_STREAMS_TEXT)
}

fn peak_of_display(described: &Value) -> Option<f32> {
    let data = described["side_data_list"].as_array()?;
    let display = data
        .iter()
        .find(|data| data["side_data_type"] == "Mastering display metadata")?;
    let (steps, steps_per_nit) = rate(&display["max_luminance"])?;
    Some((steps as f64 / steps_per_nit as f64) as f32)
}

/// The colour tags of one of ffprobe's streams. Nothing when it has none and no bit depth.
pub fn colour_of_stream(stream: &Value) -> Option<MediaColour> {
    let tag = |key: &str| {
        let text = stream[key].as_str().unwrap_or_default();
        (!text.is_empty() && text != "unknown").then(|| text.to_string())
    };
    let mut colour = MediaColour::new();
    colour.transfer = tag("color_transfer");
    colour.primaries = tag("color_primaries");
    colour.matrix = tag("color_space");
    colour.bit_depth = bit_depth(stream);
    let is_empty = colour.transfer.is_none()
        && colour.primaries.is_none()
        && colour.matrix.is_none()
        && colour.bit_depth.is_none();
    (!is_empty).then_some(colour)
}

fn bit_depth(stream: &Value) -> Option<f64> {
    static DEPTH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"p([0-9]+)(?:le|be)?$").expect("a valid pattern"));
    let raw = match &stream["bits_per_raw_sample"] {
        Value::Null => f64::NAN,
        value => json::to_number(value),
    };
    if raw > 0.0 && raw.fract() == 0.0 {
        return Some(raw);
    }
    let pixel_format = stream["pix_fmt"].as_str()?;
    let depth = DEPTH.captures(pixel_format);
    Some(depth.map_or(8.0, |depth| number::parse(&depth[1])))
}
