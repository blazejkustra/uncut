//! What an exported file really holds, read back with ffmpeg and ffprobe.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;
use uncut_media::test_support;
use uncut_render::Picture;

use crate::test_support::{SIZE, number_of};

/// Louder than anything between two clicks.
const CLICK_LEVEL: f32 = 0.1;
/// Samples in which a click and what an encoder makes of it lie.
const CLICK_LENGTH: usize = 2400;
/// How far a click may be from its place, in seconds: 24 samples.
const CLOSE: f64 = 0.0005;
const SOUND_RATE: f64 = 48_000.0;
/// Primaries, transfer and matrix, as a `colr` box numbers them.
const BT_709: [u8; 6] = [0, 1, 0, 1, 0, 1];

pub struct Finished(PathBuf);

impl Finished {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    /// The number of every picture, for films that carry them.
    pub fn numbers(&self) -> Vec<u32> {
        let (width, height) = SIZE;
        let size = format!("scale={width}:{height}:flags=area");
        let pictures = self.decoded(&[
            "-map", "0:v:0", "-vf", &size, "-f", "rawvideo", "-pix_fmt", "rgba",
        ]);
        let pictures = pictures.chunks_exact(width as usize * height as usize * 4);
        let picture = |rgba: &[u8]| Picture {
            size: SIZE,
            rgba: rgba.to_vec(),
        };
        pictures.map(|rgba| number_of(&picture(rgba))).collect()
    }

    /// The first picture of a video of the test media's size.
    pub fn picture(&self) -> Picture {
        let first = ["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba"];
        Picture {
            size: SIZE,
            rgba: self.decoded(&first),
        }
    }

    /// How much a picture of the video is like another one of its size: SSIM of the grey pictures.
    pub fn similarity(&self, number: usize, other: &Picture) -> f64 {
        let raw = self.0.with_extension("rgba");
        std::fs::write(&raw, &other.rgba).expect("a file");
        let (width, height) = other.size;
        let graph = format!(
            "[0:v]select=eq(n\\,{number}),setpts=0,format=gray[a];[1:v]setpts=0,\
             scale=out_color_matrix=bt709:out_range=tv,format=gray[b];[a][b]ssim=stats_file=-"
        );
        let tools = test_support::tools();
        let mut command = Command::new(tools.ffmpeg().expect("ffmpeg"));
        command.args(["-v", "error", "-nostdin", "-threads", "2", "-i"]);
        command
            .arg(&self.0)
            .args(["-f", "rawvideo", "-pix_fmt", "rgba"]);
        command.args(["-s", &format!("{width}x{height}"), "-i"]);
        command
            .arg(&raw)
            .args(["-lavfi", &graph, "-f", "null", "-"]);
        let said = String::from_utf8(bytes_of(&mut command)).expect("a text");
        let grey = said.split(' ').find_map(|part| part.strip_prefix("Y:"));
        grey.and_then(|share| share.parse().ok()).expect(&said)
    }

    /// The alpha in the middle of the left and of the right half of the first picture.
    pub fn alpha(&self) -> (u8, u8) {
        let filter = "alphaextract,scale=2:1:flags=area,format=gray";
        let first = ["-frames:v", "1", "-vf", filter, "-f", "rawvideo"];
        let halves = self.decoded(&first);
        (halves[0], halves[1])
    }

    /// When the clicks of a film sound, in seconds.
    pub fn clicks(&self) -> Vec<f64> {
        let sound = self.samples();
        let mut clicks = Vec::new();
        let mut at = 0;
        while let Some(ahead) = sound[at..].iter().position(|it| it.abs() > CLICK_LEVEL) {
            let from = at + ahead;
            let to = (from + CLICK_LENGTH).min(sound.len());
            clicks.push(middle_of(&sound[from..to], from) / SOUND_RATE);
            at = to;
        }
        clicks
    }

    /// Of the left channel.
    pub fn samples(&self) -> Vec<f32> {
        let sound = self.decoded(&["-map", "0:a:0", "-f", "f32le", "-ar", "48000", "-ac", "2"]);
        let samples = sound.as_chunks::<8>().0.iter();
        samples
            .map(|both| f32::from_le_bytes([both[0], both[1], both[2], both[3]]))
            .collect()
    }

    /// Fails unless the file is what a delivery of `film_with_clicks` has to be, whoever made it.
    pub fn assert_is_good(&self, codec: &str, fps: &str, numbers: &[u32]) {
        assert_eq!(self.numbers(), numbers);
        let facts = self.facts();
        let [video, sound] = &facts["streams"].as_array().expect("streams")[..] else {
            panic!("{facts}");
        };
        assert_eq!(video["codec_name"], codec);
        let tag = if codec == "h264" { "avc1" } else { "hvc1" };
        assert_eq!(video["codec_tag_string"], tag);
        assert_eq!(video["pix_fmt"], "yuv420p");
        self.assert_names_its_colours();
        assert_is_bt_709(&self.facts_of_the_pictures(codec));
        assert_eq!(
            (&video["r_frame_rate"], &video["avg_frame_rate"]),
            (&fps.into(), &fps.into())
        );
        assert_eq!(video["nb_read_packets"], numbers.len().to_string());
        assert_eq!(
            (&sound["codec_name"], &sound["sample_rate"]),
            (&"aac".into(), &"48000".into())
        );
        assert_eq!(sound["channels"], 2);
        let seconds = |of: &Value, name: &str| -> f64 {
            of[name]
                .as_str()
                .and_then(|text| text.parse().ok())
                .expect("a number")
        };
        for stream in [video, sound] {
            assert!(seconds(stream, "start_time").abs() < 1e-6, "{stream}");
        }
        let (num, den) = fps.split_once('/').expect("a fraction");
        let rate = num.parse::<f64>().expect("a number") / den.parse::<f64>().expect("a number");
        let length = numbers.len() as f64 / rate;
        assert!(
            (seconds(video, "duration") - length).abs() < 1e-3,
            "{video}"
        );
        assert!(
            (seconds(&facts["format"], "duration") - length).abs() < 0.03,
            "{facts}"
        );
        assert!(self.is_fast_to_start());
    }

    /// Fails unless its pictures and, where it says so too, its container are BT.709 of video range.
    pub fn assert_names_its_colours(&self) {
        assert_is_bt_709(&self.facts()["streams"][0]);
        let bytes = std::fs::read(&self.0).expect("the file");
        let mut boxes = bytes
            .windows(14)
            .filter(|part| part.starts_with(b"colrncl"));
        assert!(boxes.all(|part| part[8..] == BT_709), "the container's");
    }

    /// Fails unless clicks sound at these seconds, to 24 samples.
    pub fn assert_clicks_at(&self, expected: &[f64]) {
        let clicks = self.clicks();
        assert_eq!(clicks.len(), expected.len(), "{clicks:?}");
        for (click, expected) in clicks.iter().zip(expected) {
            assert!(
                (click - expected).abs() < CLOSE,
                "{clicks:?} for {expected}"
            );
        }
    }

    fn decoded(&self, output: &[&str]) -> Vec<u8> {
        let ffmpeg = test_support::tools();
        let mut command = Command::new(ffmpeg.ffmpeg().expect("ffmpeg"));
        command.args(["-v", "error", "-nostdin", "-threads", "2", "-i"]);
        command.arg(&self.0).args(output).arg("-");
        bytes_of(&mut command)
    }

    /// The format and the streams, as ffprobe has them.
    pub fn facts(&self) -> Value {
        let tools = test_support::tools();
        let mut command = Command::new(tools.ffprobe().expect("ffprobe"));
        command.args(["-v", "error", "-count_packets", "-show_format"]);
        command.args(["-show_streams", "-of", "json"]).arg(&self.0);
        serde_json::from_slice(&bytes_of(&mut command)).expect("JSON")
    }

    /// As ffprobe has them without the container, whose own words come before those of the pictures.
    fn facts_of_the_pictures(&self, codec: &str) -> Value {
        let first = self.decoded(&["-map", "0:v:0", "-c", "copy", "-frames:v", "1", "-f", codec]);
        let tools = test_support::tools();
        let mut command = Command::new(tools.ffprobe().expect("ffprobe"));
        command.args(["-v", "error", "-show_streams", "-of", "json"]);
        command.args(["-f", codec, "-i", "pipe:0"]);
        command.stdin(Stdio::piped()).stdout(Stdio::piped());
        let mut probe = command.spawn().expect("ffprobe runs");
        let mut input = probe.stdin.take().expect("its input");
        // It may know enough before the end.
        let _ = input.write_all(&first);
        drop(input);
        let said = probe.wait_with_output().expect("an answer").stdout;
        let facts: Value = serde_json::from_slice(&said).expect("JSON");
        facts["streams"][0].clone()
    }

    /// Whether the table of contents comes before the pictures, so that a video plays while it loads.
    pub fn is_fast_to_start(&self) -> bool {
        let boxes = top_boxes(&self.0);
        let place = |name: &str| boxes.iter().position(|it| it == name);
        place("moov").is_some() && place("moov") < place("mdat")
    }
}

/// A ProRes file doesn't say its range, only some versions of ffprobe do.
fn assert_is_bt_709(video: &Value) {
    for tag in ["color_space", "color_primaries", "color_transfer"] {
        assert_eq!(video[tag], "bt709", "{tag}");
    }
    if video["codec_name"] != "prores" {
        assert_eq!(video["color_range"], "tv");
    }
}

fn middle_of(piece: &[f32], from: usize) -> f64 {
    let weighed = piece.iter().zip(from..);
    let (sum, weight) = weighed.fold((0.0, 0.0), |(sum, weight), (sample, at)| {
        let power = f64::from(*sample).powi(2);
        (sum + power * at as f64, weight + power)
    });
    sum / weight
}

fn bytes_of(command: &mut Command) -> Vec<u8> {
    let output = command.stderr(Stdio::inherit()).output().expect("it runs");
    assert!(output.status.success(), "{command:?}");
    output.stdout
}

fn top_boxes(path: &Path) -> Vec<String> {
    let bytes = std::fs::read(path).expect("the file");
    let mut names = Vec::new();
    let mut at = 0;
    while let Some(head) = bytes.get(at..at + 16) {
        names.push(String::from_utf8_lossy(&head[4..8]).into_owned());
        let short = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let long = u64::from_be_bytes([
            head[8], head[9], head[10], head[11], head[12], head[13], head[14], head[15],
        ]);
        at += if short == 1 { long } else { short.max(8) } as usize;
    }
    names
}
