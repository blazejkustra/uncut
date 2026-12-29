//! Recording the screen, a window, a camera, a microphone and what this Mac plays.

mod camera;
mod devices;
mod drawn;
mod file;
mod lasting;
mod microphone;
mod receiver;
mod rights;
mod samples;
mod screen;
mod sources;
mod take;

use std::sync::Arc;

use crossbeam_channel::Sender;
use uncut_media::capture::{
    Access, CaptureProblem, Device, Input, Listen, Recorder, Right, Shot, Source, Take, TakePlan,
    Waits, Watch,
};

pub use self::drawn::{DrawnAccess, DrawnMac, drawn_recorder};
use self::samples::Picture;
use self::take::MacTake;

/// What a device sends, with the time of the computer's clock it was seen or heard at.
enum Arrival {
    Picture(f64, Picture),
    Sound(f64, Vec<[f32; 2]>),
    /// Nothing more comes.
    Ended(CaptureProblem),
}

/// A running device. It stops when this is dropped.
type Running = Box<dyn Send>;

/// Opens the devices of a take.
trait Open: Send + Sync {
    /// Returns once the device runs. Its first arrival may come later.
    fn open(
        &self,
        input: &Input,
        plan: &TakePlan,
        arrivals: Sender<Arrival>,
    ) -> Result<Running, CaptureProblem>;
}

/// The devices of this Mac.
pub fn recorder() -> Arc<dyn Recorder> {
    Arc::new(MacRecorder)
}

/// The same for a program that isn't an app. Without a connection to the window server,
/// ScreenCaptureKit ends such a program.
pub fn recorder_without_app() -> Arc<dyn Recorder> {
    objc2_core_graphics::CGMainDisplayID();
    recorder()
}

struct MacRecorder;

impl Open for MacRecorder {
    fn open(
        &self,
        input: &Input,
        plan: &TakePlan,
        arrivals: Sender<Arrival>,
    ) -> Result<Running, CaptureProblem> {
        let right = input.part().right();
        if self.access(right) != Access::Allowed {
            return Err(CaptureProblem::NotAllowed(right));
        }
        match input {
            Input::Screen(source) => screen::open_picture(source, plan, arrivals),
            Input::System => screen::open_sound(arrivals),
            Input::Camera(id, height) => {
                let camera = camera::open(id, *height, arrivals)?;
                Ok(Box::new(camera))
            }
            Input::Microphone(id) => {
                let microphone = microphone::open(id, arrivals)?;
                Ok(Box::new(microphone))
            }
        }
    }
}

impl Recorder for MacRecorder {
    fn access(&self, right: Right) -> Access {
        rights::access(right)
    }

    fn ask(&self, right: Right) -> Access {
        rights::ask(right)
    }

    fn open_settings(&self, right: Right) {
        rights::open_settings(right);
    }

    fn sources(&self) -> Result<Vec<Source>, CaptureProblem> {
        sources::list()
    }

    fn shot(&self, source: &str, most: (u32, u32)) -> Option<Shot> {
        sources::shot(source, most)
    }

    fn cameras(&self) -> Vec<Device> {
        devices::cameras()
    }

    fn microphones(&self) -> Vec<Device> {
        devices::microphones()
    }

    fn watch(&self, camera: &str) -> Result<Box<dyn Watch>, CaptureProblem> {
        if self.access(Right::Camera) != Access::Allowed {
            return Err(CaptureProblem::NotAllowed(Right::Camera));
        }
        camera::watch(camera)
    }

    fn listen(&self, microphone: &str) -> Result<Box<dyn Listen>, CaptureProblem> {
        if self.access(Right::Microphone) != Access::Allowed {
            return Err(CaptureProblem::NotAllowed(Right::Microphone));
        }
        microphone::listen(microphone)
    }

    fn prepare(&self, plan: &TakePlan, waits: &Waits) -> Result<Box<dyn Take>, CaptureProblem> {
        Ok(Box::new(MacTake::prepare(self, plan, waits)?))
    }
}
