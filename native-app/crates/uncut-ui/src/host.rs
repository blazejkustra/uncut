//! What the interface needs from outside: the player, the Mac's window and pictures of the media.
//! The app passes them in. The names are those of the engine's border, which will replace the
//! traits when it exists.

use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use uncut_core::Timeline;
use uncut_model::{Id, Modules};
use uncut_protocol::Client;

use crate::agent::Agents;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Position {
    /// Fractional while playing.
    pub frame: f64,
    pub rate: f64,
    pub waiting: bool,
}

#[derive(Clone, Debug)]
pub enum PlayerEvent {
    /// Play, pause, seek, the end. While it plays, read `position`.
    Moved(Position),
    Failed(String),
}

/// Where the canvas goes in the viewer's layer, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub layer: (u32, u32),
    pub picture: Rect,
}

/// RGBA, row by row without padding.
#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bytes: Arc<Vec<u8>>,
}

/// The line over the timeline. The player moves it together with the picture.
#[derive(Clone)]
pub struct PlayheadTrack {
    pub layer: Arc<dyn Playhead>,
    /// Window points at frame 0, and points per frame.
    pub origin: f64,
    pub per_frame: f64,
    /// Where it may show, in window points.
    pub clip: Rect,
}

pub trait Playhead: Send + Sync {
    /// `None` hides it. Without animation, from any thread.
    fn place(&self, line: Option<Rect>);
}

/// How loud what is heard now is, after the faders. The peaks are factors, 1 is the most a file
/// holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub master: [f32; 2],
    /// How far the limiter goes down, 0 or less.
    pub limiter_db: f32,
    pub momentary_lufs: Option<f32>,
    pub tracks: HashMap<Id, [f32; 2]>,
}

/// Every call returns at once.
pub trait Player: Send + Sync {
    fn show(&self, timeline: Option<Arc<Timeline>>);
    /// 1, 2, 4, 8 and their negatives.
    fn play(&self, rate: f64);
    fn pause(&self);
    fn seek(&self, frame: f64);
    /// Like `seek`, for a drag.
    fn scrub(&self, frame: f64);
    fn position(&self) -> Position;
    fn set_view(&self, view: View);
    /// Whether smaller copies may stand in for large footage.
    fn set_proxies(&self, on: bool);
    fn set_playhead(&self, playhead: Option<PlayheadTrack>);
    /// None in silence.
    fn levels(&self) -> Option<Levels>;
    /// The last picture of the viewer, for the test driver.
    fn last_picture(&self) -> Option<Pixels>;
}

/// Everything one window works with.
pub struct Outside {
    pub client: Arc<dyn Client>,
    /// What the built-in and the installed modules can do.
    pub modules: Arc<Modules>,
    pub agents: Arc<dyn Agents>,
    pub artwork: Arc<dyn Artwork>,
    pub host: Rc<dyn WindowHost>,
    pub player: MakePlayer,
}

/// The events come from any thread.
pub type MakePlayer = Box<dyn FnOnce(Box<dyn Fn(PlayerEvent) + Send + Sync>) -> Arc<dyn Player>>;

/// GPUI's `NSView`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WindowView(NonNull<c_void>);

impl WindowView {
    /// # Safety
    /// `view` is the content view of a window that is open for as long as this value is used.
    pub unsafe fn new(view: NonNull<c_void>) -> Self {
        Self(view)
    }

    pub fn as_ptr(self) -> NonNull<c_void> {
        self.0
    }
}

/// Dropping it detaches the player.
pub trait ViewerView {
    fn native_view(&self) -> NonNull<c_void>;
}

/// The Mac's windows. Main thread only.
pub trait WindowHost {
    fn open_viewer(&self, window: WindowView) -> Result<Box<dyn ViewerView>, String>;
    /// A line above everything GPUI draws in that window.
    fn open_playhead(
        &self,
        window: WindowView,
        colour: [f32; 4],
    ) -> Result<Arc<dyn Playhead>, String>;
    /// Runs GPUI's frame now.
    fn draw_now(&self, window: WindowView);
    /// The physical key of the key event being handled.
    fn key_code(&self) -> Option<u16>;
    /// Also grows the window to it.
    fn set_least_size(&self, window: WindowView, size: (f64, f64));
    fn show_without_focus(&self, window: WindowView);
    #[cfg(feature = "driver")]
    fn hands(&self, window: WindowView) -> Box<dyn crate::driver::Hands>;
}

/// The loudest sample of each slice, 0 to 255.
#[derive(Clone, Debug)]
pub struct Peaks {
    pub per_second: f64,
    pub values: Arc<Vec<u8>>,
}

pub struct ProjectCard {
    pub seconds: f64,
    pub picture: Option<Pixels>,
}

/// Pictures and peaks of the media. Every call blocks and runs on a worker.
pub trait Artwork: Send + Sync {
    /// A frame of a media of the open project, about that high.
    fn frame(&self, media: &str, seconds: f64, height: u32) -> Option<Pixels>;
    fn peaks(&self, media: &str) -> Option<Peaks>;
    /// What a recent project looks like, without opening it.
    fn project(&self, dir: &str, height: u32) -> Option<ProjectCard>;
}
