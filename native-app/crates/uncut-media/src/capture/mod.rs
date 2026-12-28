//! Recording this Mac: what can be recorded, a take of it, and how pictures and sounds that arrive
//! when they like become files that begin together and stay in time.

mod named;
mod pictures;
mod sound;
mod timing;
mod waits;

use std::fmt;
use std::path::PathBuf;

pub use named::named;
pub use pictures::PictureLine;
pub use sound::{Piece, SOUND_RATE, SoundLine};
pub use timing::Timing;
pub use waits::Waits;

/// Shorter ones are a slip of the hand.
pub const SHORTEST_TAKE: f64 = 1.0;

/// What macOS asks the user about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Right {
    /// Also for the sound this Mac plays.
    Screen,
    Camera,
    Microphone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    NotAsked,
    Allowed,
    /// The user said no, or never said yes to the screen. Only System Settings change it.
    Refused,
    /// A profile turns it off for every app.
    Restricted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Screen,
    Window,
}

/// A screen or a window.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// Stays the same while it is there.
    pub id: String,
    pub kind: SourceKind,
    pub name: String,
    /// Whose window it is.
    pub app: Option<String>,
    /// In points, on the desktop of all screens.
    pub place: [f64; 4],
}

/// A camera or a microphone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

/// RGBA, row by row without padding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Part {
    Screen,
    Camera,
    Microphone,
    System,
}

impl Part {
    pub const ALL: [Self; 4] = [Self::Screen, Self::Camera, Self::Microphone, Self::System];

    pub fn is_sound(self) -> bool {
        matches!(self, Self::Microphone | Self::System)
    }

    pub fn right(self) -> Right {
        match self {
            Self::Screen | Self::System => Right::Screen,
            Self::Camera => Right::Camera,
            Self::Microphone => Right::Microphone,
        }
    }
}

/// One of the things a take records, into a file of its own.
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// The id of a screen or window.
    Screen(String),
    /// The id of a camera, and the height of its picture.
    Camera(String, u32),
    /// The id of a microphone.
    Microphone(String),
    /// What this Mac plays.
    System,
}

impl Input {
    pub fn part(&self) -> Part {
        match self {
            Self::Screen(_) => Part::Screen,
            Self::Camera(..) => Part::Camera,
            Self::Microphone(_) => Part::Microphone,
            Self::System => Part::System,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TakePlan {
    /// Frames per second of the files.
    pub fps: f64,
    /// Each with the file it goes into. None of them exists yet.
    pub inputs: Vec<(Input, PathBuf)>,
    /// The numbers of windows that stay out of the picture.
    pub left_out: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureProblem {
    NotAllowed(Right),
    /// The screen, window or device went away.
    Gone(String),
    /// Nothing at all came from it.
    Silent(Part),
    DiskFull,
    Failed(String),
}

impl fmt::Display for CaptureProblem {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAllowed(Right::Screen) => {
                to.write_str("Uncut isn't allowed to record the screen.")
            }
            Self::NotAllowed(Right::Camera) => {
                to.write_str("Uncut isn't allowed to use the camera.")
            }
            Self::NotAllowed(Right::Microphone) => {
                to.write_str("Uncut isn't allowed to use the microphone.")
            }
            Self::Gone(what) => write!(to, "{what} isn't there any more."),
            Self::Silent(Part::Screen) => to.write_str("The screen didn't send a picture."),
            Self::Silent(Part::Camera) => to.write_str(&nothing_from("The camera")),
            Self::Silent(Part::Microphone) => to.write_str(&nothing_from("The microphone")),
            Self::Silent(Part::System) => {
                to.write_str("The sound of the Mac is missing, as none of it arrived.")
            }
            Self::DiskFull => to.write_str("The disk is full."),
            Self::Failed(why) => to.write_str(why),
        }
    }
}

/// `device` is the name of a camera or microphone.
pub fn nothing_from(device: &str) -> String {
    format!("{device} didn't send anything. Another app may be using it.")
}

impl std::error::Error for CaptureProblem {}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordedPart {
    pub part: Part,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recorded {
    /// All of them have this length and began at the same moment.
    pub seconds: f64,
    pub parts: Vec<RecordedPart>,
    /// Why other parts have no file.
    pub lost: Vec<CaptureProblem>,
}

/// Records this Mac. Calls block, some of them for seconds, and come from any thread.
pub trait Recorder: Send + Sync {
    fn access(&self, right: Right) -> Access;
    /// Lets macOS ask the user, and waits for the answer.
    fn ask(&self, right: Right) -> Access;
    /// The page of System Settings where the user can change their mind.
    fn open_settings(&self, right: Right);
    /// Screens first, then windows from front to back.
    fn sources(&self) -> Result<Vec<Source>, CaptureProblem>;
    /// What a screen or window looks like now, at most this wide and high.
    fn shot(&self, source: &str, most: (u32, u32)) -> Option<Shot>;
    fn cameras(&self) -> Vec<Device>;
    fn microphones(&self) -> Vec<Device>;
    fn watch(&self, camera: &str) -> Result<Box<dyn Watch>, CaptureProblem>;
    fn listen(&self, microphone: &str) -> Result<Box<dyn Listen>, CaptureProblem>;
    /// Opens everything the take needs. Nothing is kept until `begin`.
    fn prepare(&self, plan: &TakePlan, waits: &Waits) -> Result<Box<dyn Take>, CaptureProblem>;
}

impl fmt::Debug for dyn Recorder {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str("Recorder")
    }
}

/// A camera before a take. It closes when this is dropped.
pub trait Watch: Send {
    /// The newest picture, about this high. None until the first one.
    fn picture(&self, height: u32) -> Option<Shot>;
}

/// A microphone before a take. It closes when this is dropped.
pub trait Listen: Send {
    /// The loudest sample since the last call, 0 to 1.
    fn level(&self) -> f32;
}

/// A take. Dropping it keeps nothing.
pub trait Take: Send {
    fn begin(&mut self);
    fn pause(&mut self);
    fn resume(&mut self);
    /// Recorded so far, without the pauses.
    fn seconds(&self) -> f64;
    /// The loudest sample of the microphone since the last call, 0 to 1.
    fn level(&self) -> f32;
    /// Why it can't go on. What was recorded until then is good.
    fn problem(&self) -> Option<CaptureProblem>;
    /// Blocks until the files are complete.
    fn finish(self: Box<Self>) -> Result<Recorded, CaptureProblem>;
}
