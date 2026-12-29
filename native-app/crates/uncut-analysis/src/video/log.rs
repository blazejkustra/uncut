//! What ffmpeg says about the picture: the blur of every frame, the cuts, the frozen stretches and
//! how the picture is shown.

use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::number::{parse, round};
use uncut_core::transcript::Stretch;

use crate::messages::{duration_in, out_time_in, pattern};

static FRAME: LazyLock<Regex> =
    pattern!(r"\bframe:\s*[0-9]+\s+pts:\s*\S+\s+pts_time:\s*(-?[0-9.]+(?:e[-+]?[0-9]+)?)");
static BLUR: LazyLock<Regex> =
    pattern!(r"(?i)\blavfi\.blur=\s*(-?[0-9.]+(?:e[-+]?[0-9]+)?|nan|-?inf)");
static CUT: LazyLock<Regex> =
    pattern!(r"lavfi\.scd\.score:\s*([0-9.]+),\s*lavfi\.scd\.time:\s*(-?[0-9.]+)");
static FREEZE_START: LazyLock<Regex> =
    pattern!(r"lavfi\.freezedetect\.freeze_start:\s*(-?[0-9.]+)");
static FREEZE_END: LazyLock<Regex> = pattern!(r"lavfi\.freezedetect\.freeze_end:\s*(-?[0-9.]+)");
static STREAM: LazyLock<Regex> = pattern!(r"^\s*Stream #0:");
static SIZE: LazyLock<Regex> = pattern!(r", ([0-9]{2,5})x([0-9]{2,5})\b");
static ASPECT: LazyLock<Regex> = pattern!(r"DAR ([0-9]+):([0-9]+)");
static ROTATION: LazyLock<Regex> = pattern!(r"(?i)rotation of (-?[0-9.]+) degrees");

#[derive(Clone, Copy)]
pub(super) struct Cut {
    pub seconds: f64,
    pub score: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shape {
    pub width: f64,
    pub height: f64,
}

/// Which part of ffmpeg's description of the file is being read.
#[derive(Default, PartialEq, Eq)]
enum Part {
    #[default]
    BeforeThePicture,
    Picture,
    OtherStream,
    Done,
}

#[derive(Default)]
struct Frame {
    seconds: f64,
    blur: Option<f64>,
}

#[derive(Default)]
pub(super) struct VideoLog {
    frames: Vec<Frame>,
    pub cuts: Vec<Cut>,
    pub frozen: Vec<Stretch>,
    freeze: Option<f64>,
    pub length: Option<f64>,
    /// How much of the output is done, in seconds.
    pub reached: f64,
    /// How the picture is shown, turned as the file says.
    pub shape: Option<Shape>,
    part: Part,
}

impl VideoLog {
    pub fn read(&mut self, line: &str) {
        if let Some(found) = FRAME.captures(line) {
            self.frames.push(Frame {
                seconds: parse(&found[1]),
                blur: None,
            });
            return;
        }
        if let Some(found) = BLUR.captures(line) {
            if let Some(frame) = self.frames.last_mut() {
                frame.blur = Some(parse(&found[1])).filter(|blur| blur.is_finite());
            }
            return;
        }
        if let Some(seconds) = out_time_in(line) {
            self.reached = seconds;
            return;
        }
        if self.part != Part::Done {
            self.read_description(line);
        }
        if let Some(found) = CUT.captures(line) {
            self.cuts.push(Cut {
                seconds: parse(&found[2]),
                score: parse(&found[1]),
            });
        } else if let Some(found) = FREEZE_START.captures(line) {
            self.freeze = Some(parse(&found[1]).max(0.0));
        } else if let Some(found) = FREEZE_END.captures(line) {
            let start = self.freeze.take().unwrap_or(0.0);
            self.frozen.push(Stretch::new(start, parse(&found[1])));
        } else if self.length.is_none() {
            self.length = duration_in(line);
        }
    }

    fn read_description(&mut self, line: &str) {
        let trimmed = line.trim();
        if trimmed.starts_with("Output #") || trimmed.starts_with("Stream mapping:") {
            self.part = Part::Done;
        } else if STREAM.is_match(line) {
            let is_picture = line.contains(": Video: ") && !line.contains("(attached pic)");
            let shape = shape_in(line).filter(|_| is_picture && self.shape.is_none());
            self.part = if shape.is_some() {
                self.shape = shape;
                Part::Picture
            } else {
                Part::OtherStream
            };
        } else if self.part == Part::Picture
            && let Some(turn) = ROTATION.captures(line)
        {
            let is_quarter = round(parse(&turn[1]) / 90.0) % 2.0 != 0.0;
            self.shape = self.shape.map(|shape| shape.turned(is_quarter));
        }
    }

    pub fn blur(&self, frame: usize) -> Option<f64> {
        self.frames.get(frame)?.blur
    }

    /// When each of `count` frames is shown. One we weren't told about comes `step` after the last.
    pub fn times(&self, count: usize, step: f64) -> Vec<f64> {
        let mut times: Vec<f64> = Vec::with_capacity(count);
        for index in 0..count {
            let told = self.frames.get(index).map(|frame| frame.seconds);
            let after_last = times.last().map_or(0.0, |last| last + step);
            times.push(told.filter(|time| time.is_finite()).unwrap_or(after_last));
        }
        times
    }

    /// A picture that is still frozen stays so to the end.
    pub fn close_freeze(&mut self, end: f64) {
        if let Some(start) = self.freeze.take().filter(|start| end > *start) {
            self.frozen.push(Stretch::new(start, end));
        }
    }
}

impl Shape {
    fn turned(self, is_quarter: bool) -> Self {
        if is_quarter {
            Self {
                width: self.height,
                height: self.width,
            }
        } else {
            self
        }
    }
}

fn shape_in(line: &str) -> Option<Shape> {
    let size = SIZE.captures(line)?;
    let (width, height) = (parse(&size[1]), parse(&size[2]));
    let aspect = ASPECT.captures(line);
    let width = aspect.map_or(width, |aspect| {
        round(height * parse(&aspect[1]) / parse(&aspect[2]))
    });
    Some(Shape { width, height })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_cuts_freezes_and_the_shape_are_read() {
        let mut log = VideoLog::default();
        let lines = [
            "  Duration: 00:00:04.00, start: 0.0",
            "  Stream #0:0(und): Video: h264 (High), yuv420p, 1440x1080 [SAR 4:3 DAR 16:9], 30 fps",
            "      displaymatrix: rotation of -90.00 degrees",
            "  Stream #0:1(und): Video: mjpeg, yuvj420p, 320x240 (attached pic)",
            "Stream mapping:",
            "[Parsed_metadata_5 @ 0x1] frame:0    pts:0       pts_time:0",
            "[Parsed_metadata_5 @ 0x1] lavfi.blur=5.25",
            "[Parsed_metadata_5 @ 0x1] frame:1    pts:512     pts_time:0.0333333",
            "[Parsed_metadata_5 @ 0x1] lavfi.blur=nan",
            "[Parsed_scdet_2 @ 0x1] lavfi.scd.score: 41.500, lavfi.scd.time: 0.0333333",
            "[freezedetect @ 0x1] lavfi.freezedetect.freeze_start: 1.5",
            "out_time_us=2000000",
        ];
        lines.iter().for_each(|line| log.read(line));
        log.close_freeze(4.0);
        let shape = Shape {
            width: 1080.0,
            height: 1920.0,
        };
        assert_eq!(log.shape, Some(shape));
        assert_eq!((log.length, log.reached), (Some(4.0), 2.0));
        assert_eq!((log.blur(0), log.blur(1)), (Some(5.25), None));
        assert_eq!(log.times(3, 0.5), [0.0, 0.0333333, 0.5333333]);
        assert_eq!((log.cuts[0].seconds, log.cuts[0].score), (0.0333333, 41.5));
        assert_eq!(log.frozen, [Stretch::new(1.5, 4.0)]);
    }
}
