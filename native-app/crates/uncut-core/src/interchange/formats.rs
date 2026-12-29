//! The size, rate and colour of the timeline and of the files on it, each once.

use uncut_compat::number::{round, to_text};
use uncut_model::{Canvas, Frame, Media, MediaColour, MediaKind};

const REC_709: &str = "1-1-1 (Rec. 709)";

/// How long a frame is, as a fraction of a second. The NTSC rates have 1001 thousandths of it.
#[derive(Clone, Copy)]
pub(super) struct FrameLength {
    part: f64,
    whole: f64,
}

impl FrameLength {
    pub fn new(fps: f64) -> Self {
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
    pub fn time(self, frames: Frame) -> String {
        if frames == 0.0 {
            return "0s".to_owned();
        }
        let halves = to_text(round(frames * 2.0) * self.part);
        format!("{halves}/{}s", to_text(self.whole * 2.0))
    }

    /// Counts thousandths of a frame, for what a speed makes of whole ones.
    pub fn fine_time(self, frames: Frame) -> String {
        if frames.fract() == 0.0 {
            return self.time(frames);
        }
        let parts = to_text(round(frames * 1000.0) * self.part);
        format!("{parts}/{}s", to_text(self.whole * 1000.0))
    }

    /// One frame.
    pub fn one(self) -> String {
        format!("{}/{}s", to_text(self.part), to_text(self.whole))
    }
}

pub(super) struct Formats {
    /// The first is the timeline's.
    lines: Vec<String>,
    /// The number in the id of the second. The first is `r1`.
    after: usize,
}

impl Formats {
    /// `after`: how many ids are in use.
    pub fn new(canvas: &Canvas, after: usize) -> Self {
        let timeline = moving(canvas.width, canvas.height, canvas.fps, REC_709);
        Self {
            lines: vec![timeline],
            after,
        }
    }

    pub fn timeline(&self) -> String {
        element("r1", &self.lines[0])
    }

    /// Those of the files that differ from the timeline's.
    pub fn others(&self) -> impl Iterator<Item = String> {
        let others = self.lines.iter().enumerate().skip(1);
        others.map(|(index, line)| element(&self.id(index), line))
    }

    pub fn of_media(&mut self, media: &Media) -> String {
        let Some(line) = line_of(media) else {
            return self.id(0);
        };
        let known = self.lines.iter().position(|known| *known == line);
        let index = known.unwrap_or_else(|| {
            self.lines.push(line);
            self.lines.len() - 1
        });
        self.id(index)
    }

    fn id(&self, index: usize) -> String {
        match index {
            0 => "r1".to_owned(),
            index => format!("r{}", self.after + index),
        }
    }
}

fn element(id: &str, line: &str) -> String {
    format!(r#"<format id="{id}" {line}/>"#)
}

fn moving(width: f64, height: f64, fps: f64, colour: &str) -> String {
    let frame = FrameLength::new(fps).one();
    let (width, height) = (to_text(width), to_text(height));
    format!(r#"frameDuration="{frame}" width="{width}" height="{height}" colorSpace="{colour}""#)
}

/// None when nobody knows what the file is like.
fn line_of(media: &Media) -> Option<String> {
    let probe = media.probe.as_ref();
    let size = probe.and_then(|probe| probe.width.zip(probe.height));
    if media.kind == MediaKind::Image {
        let size = size.map(|(width, height)| {
            let (width, height) = (to_text(width), to_text(height));
            format!(r#" width="{width}" height="{height}""#)
        });
        let size = size.unwrap_or_default();
        return Some(format!(r#"name="FFVideoFormatRateUndefined"{size}"#));
    }
    let fps = probe?.fps.filter(|fps| *fps > 0.0)?;
    let (width, height) = size?;
    let colour = colour_space(probe?.colour.as_ref());
    Some(moving(width, height, fps, colour))
}

fn colour_space(colour: Option<&MediaColour>) -> &'static str {
    let is_wide = |colour: &MediaColour| colour.primaries.as_deref() == Some("bt2020");
    match colour.and_then(|colour| colour.transfer.as_deref()) {
        Some("arib-std-b67") => "9-18-9 (Rec. 2020 HLG)",
        Some("smpte2084") => "9-16-9 (Rec. 2020 PQ)",
        _ if colour.is_some_and(is_wide) => "9-1-9 (Rec. 2020)",
        _ => REC_709,
    }
}
