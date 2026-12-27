use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;
use uncut_model::{Frame, Id};
use uncut_protocol::{Answer, LogoSlot};

use super::{Edit, Picture};

/// Cells next to and under one another, each with a line of text below it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    pub columns: u32,
    pub rows: u32,
    /// Without the line of text.
    pub cell: (u32, u32),
    pub size: (u32, u32),
}

impl Grid {
    /// Between cells, and around them.
    pub const GAP: u32 = 6;
    /// The line of text under a cell.
    pub const CAPTION: u32 = 22;

    /// The left top corner of a cell. They go from left to right, then down.
    pub fn corner(&self, place: u32) -> (u32, u32) {
        let (column, row) = (place % self.columns, place / self.columns);
        let across = self.cell.0 + Self::GAP;
        let down = self.cell.1 + Self::CAPTION + Self::GAP;
        (Self::GAP + column * across, Self::GAP + row * down)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    pub grid: Grid,
    /// One for each picture.
    pub captions: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct FramesAsked {
    pub edit: Edit,
    pub frames: Vec<Frame>,
    /// Of each picture that isn't a cell of a sheet.
    pub size: (u32, u32),
    /// All of them in one picture.
    pub sheet: Option<Sheet>,
    /// Whether to read the words of the graphics, and to run all of them as an export would.
    pub is_look: bool,
    /// Whether to look for shakes and slivers between frames that follow each other.
    pub is_run: bool,
}

/// A line of a graphic's text on a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct ShownWords {
    pub text: String,
    /// In canvas pixels.
    pub font_size: f64,
    pub opacity: f64,
    /// In canvas pixels.
    pub blur: f64,
}

/// What the graphics of a frame say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadFrame {
    pub words: Vec<ShownWords>,
    /// Whether it also shows something whose words can't be read.
    pub has_unread: bool,
    /// Graphics that aren't drawn, and why.
    pub left_out: Vec<String>,
}

/// A part of the picture that moves by a pixel and comes straight back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shake {
    pub frame: i64,
    /// The frame it is back on.
    pub back: i64,
    pub is_up: bool,
    /// x, y, width and height in canvas pixels.
    pub area: [usize; 4],
    pub tiles: usize,
}

/// A line of one pixel along an edge that isn't like the picture inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sliver {
    /// "left", "right", "top" or "bottom".
    pub edge: &'static str,
    pub start: i64,
    pub end: i64,
}

#[derive(Clone, Debug, Default)]
pub struct FramesDrawn {
    /// One for each frame, or the sheet.
    pub pictures: Vec<Picture>,
    /// One for each frame of a look.
    pub read: Vec<ReadFrame>,
    /// Why an export would stop at a graphic.
    pub broken: Option<String>,
    pub shakes: Vec<Shake>,
    pub slivers: Vec<Sliver>,
}

/// Moments of a video or a picture on disk.
#[derive(Clone, Debug)]
pub struct FileFrames {
    pub file: PathBuf,
    /// As it is shown.
    pub size: (u32, u32),
    pub seconds: Vec<f64>,
    pub sheet: Sheet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Video,
    Picture,
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FileInfo {
    pub kind: FileKind,
    /// As it is shown.
    pub size: Option<(u32, u32)>,
    pub seconds: Option<f64>,
}

/// In canvas pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Debug)]
pub enum Measuring {
    /// The mix as it is exported.
    Sound,
    Colour {
        frames: Vec<Frame>,
        clips: Vec<Id>,
    },
    Position {
        frames: Vec<Frame>,
        region: Region,
    },
}

/// Small grey pictures of the edit, to compare frames with each other.
#[derive(Clone, Debug)]
pub struct SamplesAsked {
    pub edit: Edit,
    /// In the order they are played.
    pub frames: Vec<i64>,
    pub size: (u32, u32),
    /// Frames that aren't drawn by then are left out.
    pub within: Duration,
}

/// Draws as the export draws, away from the preview. A refusal's message says why it couldn't.
pub trait FrameRenderer: Send + Sync {
    fn draw(&self, asked: FramesAsked) -> Answer<FramesDrawn>;
    fn draw_file(&self, asked: FileFrames) -> Answer<Picture>;
    fn look_at(&self, file: PathBuf) -> Answer<FileInfo>;
    /// An SVG, PNG, JPEG, WebP or GIF, alone on the backdrop that the slot is for. The mark's is grey.
    fn draw_logo(&self, file: PathBuf, slot: LogoSlot) -> Answer<Picture>;
    /// Frames with a byte for each pixel.
    fn sample(&self, asked: SamplesAsked) -> Answer<Vec<(i64, Vec<u8>)>>;
    /// As the tool `measure` answers. None when nothing sounds.
    fn measure(&self, edit: Edit, what: Measuring) -> Answer<Option<Value>>;
}
