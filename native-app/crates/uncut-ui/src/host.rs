//! What the interface needs from outside: the player, the Mac's window and pictures of the media.
//! The app passes them in.

use std::any::Any;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use uncut_core::Timeline;
use uncut_engine::NodeBox;
use uncut_media::capture::Recorder;
use uncut_model::{Id, Item, Media, Modules, Project, Theme};
use uncut_protocol::{Client, SaveMulti};
use uncut_script::FoundElements;

pub use uncut_core::clip_box::Rect;
pub use uncut_engine::{
    EngineError, PlayerEvent, PlayerStats, Playhead, PlayheadTrack, Position, TellPlayer, View,
    ViewerView, WindowView,
};

use crate::agent::Agents;
use crate::away::Elsewhere;

/// RGBA, row by row without padding.
#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bytes: Arc<Vec<u8>>,
}

/// How loud each side of a sound is, as factors: 1 is the most a file holds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loud {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
}

/// How loud what is heard now is, after the faders.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub master: Loud,
    /// How far the limiter goes down, 0 or less.
    pub limiter_db: f32,
    pub momentary_lufs: Option<f32>,
    pub tracks: HashMap<Id, Loud>,
}

/// What plays in the viewer: the engine's player, or a clock with drawings in the tests of odd
/// states. Every call returns at once unless it says otherwise.
pub trait Playback: Send + Sync {
    fn show(&self, timeline: Option<Arc<Timeline>>);
    /// One media on its own, from its first frame, in place of the timeline.
    fn show_source(&self, media: &Media, fps: f64);
    /// 1, 2, 4, 8 and their negatives.
    fn play(&self, rate: f64);
    fn pause(&self);
    fn seek(&self, frame: f64);
    /// Like `seek`, for a drag. The sound stops until `end_scrub`.
    fn scrub(&self, frame: f64);
    fn end_scrub(&self);
    /// Of the preview only, 0 to 1.
    fn set_volume(&self, volume: f32);
    /// What brings the mix to its target, before the limiter.
    fn set_loudness_gain(&self, db: f64);
    fn position(&self) -> Position;
    fn open_viewer(
        &self,
        host: &dyn WindowHost,
        window: WindowView,
    ) -> Result<Box<dyn ViewerView>, EngineError>;
    fn set_view(&self, view: View);
    /// Whether smaller copies may stand in for large footage.
    fn set_proxies(&self, on: bool);
    fn set_playhead(&self, playhead: Option<PlayheadTrack>);
    /// None in silence.
    fn levels(&self) -> Option<Levels>;
    fn stats(&self) -> PlayerStats;
    /// The last picture of the viewer, for the test driver. Blocks up to a second.
    fn last_picture(&self) -> Option<Pixels>;
}

/// What becomes of a sound of the library that was asked to be heard.
#[derive(Clone, Debug, PartialEq)]
pub enum Hearing {
    Plays { seconds: f64 },
    Ended,
    Failed(String),
}

pub type TellHearing = Box<dyn Fn(Hearing) + Send + Sync>;

/// Plays one sound of the library at a time, beside the player.
pub trait Ear: Send + Sync {
    /// Plays a sound from its start in place of the one before, which ends without a word. `tell`
    /// comes from any thread.
    fn hear(&self, sound: &str, tell: TellHearing);
    fn hush(&self);
    /// Seconds into the sound that is heard now.
    fn heard(&self) -> Option<f64>;
    /// The loudest part of each slice of a sound, 0 to 1. Blocks.
    fn outline(&self, sound: &str, slices: usize) -> Option<Vec<f32>>;
}

/// Where the takes of a project go. Calls are short and may come from any thread.
pub trait TakeFolders: Send + Sync {
    /// The folder of a take with several files, or the one for all takes.
    fn make(&self, project: &Path, take: Option<&str>) -> Result<PathBuf, String>;
    /// A file for a recording that a voice is made of. The one before goes.
    fn voice(&self) -> Result<PathBuf, String>;
    /// Notes a take that begins, so that it can still be saved after a crash.
    fn note(&self, project: &Path, take: &SaveMulti);
    /// A take that isn't kept: its folder or its file.
    fn remove(&self, take: &Path);
}

/// What a window records this Mac with.
#[derive(Clone)]
pub struct Studio {
    pub recorder: Arc<dyn Recorder>,
    pub folders: Arc<dyn TakeFolders>,
}

/// Everything one window works with.
pub struct Outside {
    pub client: Arc<dyn Client>,
    /// What the built-in and the installed modules can do.
    pub modules: Arc<Modules>,
    pub agents: Arc<dyn Agents>,
    pub artwork: Arc<dyn Artwork>,
    pub host: Rc<dyn WindowHost>,
    pub ear: Arc<dyn Ear>,
    pub studio: Studio,
    pub player: MakePlayer,
    /// The other computer that all of it is on.
    pub elsewhere: Option<Arc<dyn Elsewhere>>,
    /// Called when the window comes to the front.
    pub came_forward: Box<dyn Fn()>,
    /// What ends with the window, after everything else of it.
    pub kept: Box<dyn Any>,
}

/// The events come from any thread.
pub type MakePlayer = Box<dyn FnOnce(TellPlayer) -> Arc<dyn Playback>>;

/// A link from a browser over the window. The places are in points from its top left.
#[derive(Clone, Debug, PartialEq)]
pub enum LinkDrag {
    Entered { link: String, at: (f64, f64) },
    Moved { at: (f64, f64) },
    Dropped { at: (f64, f64) },
    Left,
}

/// A place on the screens as macOS counts: up from the bottom of the first one.
pub type Corner = (f64, f64);

/// Answers whether the link can be let go here.
pub type TellLink = Box<dyn Fn(LinkDrag) -> bool>;

/// The Mac's windows. Main thread only.
pub trait WindowHost: uncut_engine::WindowHost {
    /// The physical key of the key event being handled.
    fn key_code(&self) -> Option<u16>;
    /// Also grows the window to it.
    fn set_least_size(&self, window: WindowView, size: (f64, f64));
    /// Keeps its upper left corner where it can, and stays on the screen.
    fn set_size(&self, window: WindowView, size: (f64, f64));
    /// Its upper left corner.
    fn corner(&self, window: WindowView) -> Option<Corner>;
    /// With this corner when that is on the same screen, else in the middle.
    fn stand(&self, window: WindowView, size: (f64, f64), corner: Option<Corner>);
    /// None when the window isn't in the full screen. Else it turns true when the window has left it,
    /// which takes macOS a second.
    fn leaves_full_screen(&self, window: WindowView) -> Option<Rc<Cell<bool>>>;
    fn show_without_focus(&self, window: WindowView);
    fn take_links(&self, window: WindowView, tell: TellLink);
    /// As its red button does.
    fn close(&self, window: WindowView);
    /// What macOS calls the window.
    fn window_number(&self, window: WindowView) -> Option<u32>;
    /// A bar over the app's icon, 0 to 1. None takes it away.
    fn set_dock_progress(&self, part: Option<f64>);
    /// `tell` hears when the Dock, a logout or a shutdown wants the app to quit. They wait for
    /// `answer_quit`.
    fn listen_for_quit(&self, tell: Box<dyn Fn()>);
    /// False when nobody outside of the app waits.
    fn answer_quit(&self, may_quit: bool) -> bool;
    /// `tell` hears whether the system asks for less motion, now and after every change.
    fn listen_for_reduced_motion(&self, tell: Box<dyn Fn(bool)>);
    /// Returns where the folder is in the Bin.
    fn move_to_bin(&self, folder: &Path) -> Result<PathBuf, String>;
    /// Of the system, as "27.2".
    fn system_version(&self) -> Option<String>;
    #[cfg(feature = "driver")]
    fn hands(&self, window: WindowView) -> Box<dyn crate::driver::Hands>;
}

/// The loudest sample of each slice, 0 to 255.
#[derive(Clone, Debug)]
pub struct Peaks {
    pub per_second: f64,
    pub values: Arc<Vec<u8>>,
    /// The loud parts of it, 1 for the loudest there is. A single bang doesn't count.
    loud: f32,
}

/// As loud as a quiet sound is drawn.
const READABLE: f32 = 0.7;
const MOST_BOOST: f32 = 32.0;

impl Peaks {
    pub fn new(per_second: f64, values: Vec<u8>) -> Self {
        let mut sorted = values.clone();
        sorted.sort_unstable();
        let loud = sorted.get(sorted.len() * 99 / 100).copied().unwrap_or(0);
        Self {
            per_second,
            values: Arc::new(values),
            loud: f32::from(loud) / 255.0,
        }
    }

    /// How much taller it is drawn at this volume, so that a quiet sound can be read too.
    pub fn boost(&self, gain: f32) -> f32 {
        let loud = self.loud.max(1.0 / 255.0) * gain.max(1.0);
        (READABLE / loud).clamp(1.0, MOST_BOOST)
    }
}

pub struct ProjectCard {
    pub seconds: f64,
    pub picture: Option<Pixels>,
}

/// A frame of a media.
pub enum Found {
    Here(Pixels),
    /// Another picture of it stands in until the frames along it are made.
    Meanwhile(Option<Pixels>),
    Missing,
}

/// Draws frames of the project, one after another. It keeps files open meanwhile.
pub trait Grab: Send {
    /// About that high. Blocks.
    fn grab(&mut self, timeline: &Arc<Timeline>, frame: f64, height: u32) -> Option<Pixels>;
}

/// Finds the parts of graphics in the picture, one graphic after another. It keeps the scripts open
/// meanwhile.
pub trait Measure: Send {
    /// The named nodes at a frame of the item, the lowest first. Blocks.
    fn boxes(&mut self, project: &Arc<Project>, item: &Arc<Item>, local: f64) -> Vec<NodeBox>;
}

/// Pictures and peaks of the media. Every call blocks and runs on a worker.
pub trait Artwork: Send + Sync {
    /// The one picture that stands for a media.
    fn poster(&self, media: &str) -> Option<Pixels>;
    /// A frame of a media of the open project, about that high.
    fn frame(&self, media: &str, seconds: f64, height: u32) -> Found;
    /// Makes the frames along a media that `frame` had to replace. True when they are there.
    fn make_frames(&self, media: &str) -> bool;
    fn peaks(&self, media: &str) -> Option<Peaks>;
    /// Of a media of any project, by its id in the list of recent media.
    fn recent(&self, id: &str) -> Option<Pixels>;
    /// Of a second of a clip that the search in the footage found.
    fn moment(&self, fingerprint: &str, second: u32) -> Option<Pixels>;
    /// The elements in the script of a graphic, without what the item changes. Blocks.
    fn elements(&self, project: &Arc<Project>, item: &Item) -> Result<FoundElements, String>;
    /// None where nothing can draw a frame.
    fn grab(&self) -> Option<Box<dyn Grab>>;
    /// None where nothing can run a graphic.
    fn measure(&self) -> Option<Box<dyn Measure>>;
    /// What a recent project looks like, without opening it.
    fn project(&self, dir: &str, height: u32) -> Option<ProjectCard>;
    /// A few words in every style of captions, by the style's id.
    fn caption_styles(&self, theme: Option<&Theme>) -> Vec<(&'static str, Pixels)>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_sounds_are_drawn_taller_and_loud_ones_as_they_are() {
        let loud = Peaks::new(10.0, vec![200; 50]);
        assert_eq!((loud.boost(1.0), loud.boost(0.5)), (1.0, 1.0));
        let mut values = vec![10; 200];
        values[7] = 250;
        let quiet = Peaks::new(10.0, values);
        assert!((quiet.boost(1.0) * 10.0 / 255.0 - READABLE).abs() < 0.01);
        assert_eq!(quiet.boost(0.5), quiet.boost(1.0));
        assert!((quiet.boost(10.0) * 10.0 * 10.0 / 255.0 - READABLE).abs() < 0.01);
        assert_eq!(quiet.boost(20.0), 1.0);
        assert_eq!(Peaks::new(10.0, vec![0; 9]).boost(1.0), 32.0);
    }
}
