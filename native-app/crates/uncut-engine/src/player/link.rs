//! The way to the render thread.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crossbeam_channel::Sender;
use uncut_core::Timeline;
use uncut_media::FrameSource;
use uncut_model::Id;
use uncut_render::Picture;
use uncut_scene::Fonts;

use super::View;
use super::screen::Screen;
use crate::{Pacer, PlayheadTrack};

pub type Waker = Arc<dyn Fn() + Send + Sync>;

pub enum Task {
    Scene(Arc<Scene>),
    View(View),
    Playhead(Option<PlayheadTrack>),
    Attach(Box<dyn Screen>, Box<dyn Pacer>),
    /// The screen with this number goes.
    Detach(u64),
    Redraw,
    /// Lets go of finished frames.
    Settle,
    /// The program with this number shows nothing, or nothing yet.
    Clear(u64),
    Picture(Sender<Option<Picture>>),
    Quit,
}

/// Everything a picture is made of, but the moment.
pub struct Scene {
    /// The number of the program.
    pub program: u64,
    pub timeline: Arc<Timeline>,
    pub fonts: Arc<Fonts>,
    /// The texts of the SVG files, by media.
    pub drawings: Arc<HashMap<Id, Arc<str>>>,
    /// By item. One that isn't here yet gets its lane soon.
    pub lanes: HashMap<Id, Slot>,
}

#[derive(Clone)]
pub struct Slot {
    pub lane: Option<Feed>,
    /// Takes the place of `lane` as soon as it has the frame that is due.
    pub successor: Option<Feed>,
    /// There is nothing to wait for: its file can't be played.
    pub is_lost: bool,
}

#[derive(Clone)]
pub struct Feed {
    pub source: Arc<dyn FrameSource>,
    /// A picture that stays is never one of a proxy.
    pub is_proxy: bool,
}

/// Tasks go through a channel, and the waker of the thread's pacer tells it to look. Being woken
/// without a task means that a frame arrived or that the transport changed.
pub struct Link {
    tasks: Sender<Task>,
    waker: Mutex<Waker>,
}

impl Link {
    pub fn new(tasks: Sender<Task>, waker: Waker) -> Arc<Self> {
        Arc::new(Self {
            tasks,
            waker: Mutex::new(waker),
        })
    }

    pub fn send(&self, task: Task) {
        // Without a render thread nothing is drawn, and nobody is left to tell.
        let _ = self.tasks.send(task);
        self.wake();
    }

    pub fn wake(&self) {
        let waker = Arc::clone(&self.lock());
        waker();
    }

    /// For the render thread, when it changes its pacer. It looks for tasks once more afterwards.
    pub fn set_waker(&self, waker: Waker) {
        *self.lock() = waker;
    }

    fn lock(&self) -> MutexGuard<'_, Waker> {
        self.waker.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
