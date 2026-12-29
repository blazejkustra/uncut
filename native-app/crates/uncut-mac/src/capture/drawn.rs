//! Devices that are drawn, for tests and for showing the app without anybody's screen or voice. At
//! every full second of the computer's clock all of them flash or beep.

use std::path::PathBuf;
use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::Sender;
use objc2_core_foundation::CFRetained;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use uncut_media::capture::{
    Access, CaptureProblem, Device, Input, Listen, Part, Recorder, Right, SOUND_RATE, Shot, Source,
    SourceKind, Take, TakePlan, Waits, Watch,
};

use super::devices::now;
use super::samples::Picture;
use super::take::MacTake;
use super::{Arrival, Open, Running};

const SCREEN: (usize, usize) = (1920, 1080);
const FLASH: f64 = 0.1;
const CHUNK: usize = 512;

/// What macOS would say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DrawnAccess {
    #[default]
    Allowed,
    /// Allowed as soon as somebody asks.
    NotAsked,
    /// Until somebody opens System Settings.
    Refused,
}

#[derive(Clone, Default)]
pub struct DrawnMac {
    pub access: DrawnAccess,
    /// The window is closed as soon as this file is there.
    pub closed: Option<PathBuf>,
    /// There is no camera and no microphone while this file is there.
    pub unplugged: Option<PathBuf>,
    /// Devices that open and never send anything.
    pub silent: Vec<Part>,
}

struct Drawn {
    mac: DrawnMac,
    has_asked: AtomicBool,
    has_opened_settings: AtomicBool,
}

pub fn drawn_recorder(mac: DrawnMac) -> Arc<dyn Recorder> {
    Arc::new(Drawn {
        mac,
        has_asked: AtomicBool::new(false),
        has_opened_settings: AtomicBool::new(false),
    })
}

fn is_there(file: Option<&PathBuf>) -> bool {
    file.is_some_and(|file| file.exists())
}

/// A thread that stops when this is dropped.
struct Machine {
    is_over: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Machine {
    fn drop(&mut self) {
        self.is_over.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

/// Calls `step` with the time, again and again, until it returns false.
fn repeat(every: f64, mut step: impl FnMut(f64) -> bool + Send + 'static) -> Machine {
    let is_over = Arc::<AtomicBool>::default();
    let over = Arc::clone(&is_over);
    let thread = thread::spawn(move || {
        let mut at = now();
        while !over.load(Ordering::Relaxed) && step(at) {
            at += every;
            thread::sleep(Duration::from_secs_f64((at - now()).max(0.0)));
        }
    });
    Machine {
        is_over,
        thread: Some(thread),
    }
}

fn is_flash(at: f64) -> bool {
    at.rem_euclid(1.0) < FLASH
}

impl Drawn {
    fn check(&self, right: Right) -> Result<(), CaptureProblem> {
        match self.access(right) {
            Access::Allowed => Ok(()),
            _ => Err(CaptureProblem::NotAllowed(right)),
        }
    }

    /// A screen sends a picture only when something changes.
    fn screen(&self, id: &str, arrivals: Sender<Arrival>) -> Machine {
        let (look, closed) = (Look::of(id), self.mac.closed.clone());
        let mut shown = None;
        repeat(1.0 / 60.0, move |at| {
            if is_there(closed.as_ref()) {
                let gone = CaptureProblem::Gone("The window".into());
                arrivals.try_send(Arrival::Ended(gone)).ok();
                return false;
            }
            let state = (is_flash(at), (at * 10.0) as i64);
            if shown != Some(state) {
                shown = Some(state);
                let picture = draw(look, SCREEN, at);
                arrivals.try_send(Arrival::Picture(at, picture)).ok();
            }
            true
        })
    }

    fn camera(height: u32, arrivals: Sender<Arrival>) -> Machine {
        let size = (height as usize * 16 / 9 / 2 * 2, height as usize);
        repeat(1.0 / 30.0, move |at| {
            let picture = draw(Look::Person, size, at);
            arrivals.try_send(Arrival::Picture(at, picture)).ok();
            true
        })
    }

    fn sound(pitch: f64, mut hear: impl FnMut(f64, Vec<[f32; 2]>) + Send + 'static) -> Machine {
        let rate = f64::from(SOUND_RATE);
        repeat(CHUNK as f64 / rate, move |at| {
            let samples = (0..CHUNK).map(|index| {
                let time = at + index as f64 / rate;
                let turn = (time.rem_euclid(1.0) * pitch * std::f64::consts::TAU).sin();
                let loud = if is_flash(time) { 0.5 } else { 0.02 };
                [(turn * loud) as f32; 2]
            });
            hear(at, samples.collect());
            true
        })
    }
}

impl Open for Drawn {
    fn open(
        &self,
        input: &Input,
        _: &TakePlan,
        arrivals: Sender<Arrival>,
    ) -> Result<Running, CaptureProblem> {
        self.check(input.part().right())?;
        if self.mac.silent.contains(&input.part()) {
            return Ok(Box::new(arrivals));
        }
        let hear = move |arrivals: &Sender<Arrival>, at, samples| {
            arrivals.try_send(Arrival::Sound(at, samples)).ok();
        };
        Ok(Box::new(match input {
            Input::Screen(id) => self.screen(id, arrivals),
            Input::Camera(_, height) => Self::camera(*height, arrivals),
            Input::Microphone(_) => Self::sound(1000.0, move |at, all| hear(&arrivals, at, all)),
            Input::System => Self::sound(440.0, move |at, all| hear(&arrivals, at, all)),
        }))
    }
}

impl Recorder for Drawn {
    fn access(&self, _: Right) -> Access {
        match self.mac.access {
            DrawnAccess::Allowed => Access::Allowed,
            DrawnAccess::Refused if self.has_opened_settings.load(Ordering::Relaxed) => {
                Access::Allowed
            }
            DrawnAccess::Refused => Access::Refused,
            DrawnAccess::NotAsked if self.has_asked.load(Ordering::Relaxed) => Access::Allowed,
            DrawnAccess::NotAsked => Access::NotAsked,
        }
    }

    fn ask(&self, right: Right) -> Access {
        self.has_asked.store(true, Ordering::Relaxed);
        self.access(right)
    }

    fn open_settings(&self, _: Right) {
        self.has_opened_settings.store(true, Ordering::Relaxed);
    }

    fn sources(&self) -> Result<Vec<Source>, CaptureProblem> {
        self.check(Right::Screen)?;
        let window = |number: u32, name: &str, app: &str| Source {
            id: format!("window:{number}"),
            kind: SourceKind::Window,
            name: name.into(),
            app: Some(app.into()),
            place: [80.0, 80.0, 1200.0, 675.0],
        };
        Ok(vec![
            Source {
                id: "screen:1".into(),
                kind: SourceKind::Screen,
                name: "Screen 1".into(),
                app: None,
                place: [0.0, 0.0, 1920.0, 1080.0],
            },
            window(2, "Cook in Buddy", "Simulator"),
            window(3, "Recipe of the day", "Safari"),
            window(4, "notes.md", "TextEdit"),
            window(5, "zsh", "Terminal"),
        ])
    }

    fn shot(&self, source: &str, most: (u32, u32)) -> Option<Shot> {
        self.check(Right::Screen).ok()?;
        let height = most.1.min(most.0 * 9 / 16);
        draw(Look::of(source), SCREEN, now() + FLASH).small(height)
    }

    fn cameras(&self) -> Vec<Device> {
        if is_there(self.mac.unplugged.as_ref()) {
            return Vec::new();
        }
        let camera = |id: &str, name: &str| Device {
            id: id.into(),
            name: name.into(),
        };
        vec![
            camera("drawn", "Drawn camera"),
            camera("other", "Desk camera"),
        ]
    }

    fn microphones(&self) -> Vec<Device> {
        if is_there(self.mac.unplugged.as_ref()) {
            return Vec::new();
        }
        vec![Device {
            id: "drawn".into(),
            name: "Drawn microphone".into(),
        }]
    }

    fn watch(&self, _: &str) -> Result<Box<dyn Watch>, CaptureProblem> {
        self.check(Right::Camera)?;
        Ok(Box::new(DrawnCamera))
    }

    fn listen(&self, _: &str) -> Result<Box<dyn Listen>, CaptureProblem> {
        self.check(Right::Microphone)?;
        Ok(Box::new(DrawnMicrophone))
    }

    fn prepare(&self, plan: &TakePlan, waits: &Waits) -> Result<Box<dyn Take>, CaptureProblem> {
        Ok(Box::new(MacTake::prepare(self, plan, waits)?))
    }
}

struct DrawnCamera;

impl Watch for DrawnCamera {
    fn picture(&self, height: u32) -> Option<Shot> {
        draw(Look::Person, (1280, 720), now() + FLASH).small(height)
    }
}

struct DrawnMicrophone;

impl Listen for DrawnMicrophone {
    fn level(&self) -> f32 {
        (0.25 + 0.2 * (now() * 3.0).sin()) as f32
    }
}

#[derive(Clone, Copy)]
enum Look {
    /// With windows on it.
    Screen,
    Window(u8),
    Person,
}

/// Luma and the two colours.
type Paint = (u8, u8, u8);

const FLASHED: Paint = (235, 128, 128);

impl Look {
    fn of(id: &str) -> Self {
        let number = id.strip_prefix("window:").and_then(|id| id.parse().ok());
        number.map_or(Self::Screen, Self::Window)
    }

    /// At a place from 0 to 1, with x stretched by the shape of the picture.
    fn paint(self, x: f64, y: f64, at: f64) -> Paint {
        let in_box = |left: f64, top: f64, width: f64, height: f64| {
            (left..left + width).contains(&x) && (top..top + height).contains(&y)
        };
        let clock = (at * 10.0).floor() / 10.0;
        match self {
            Self::Person => {
                let away = |cx: f64, cy: f64, rx: f64, ry: f64| {
                    ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2)
                };
                let nod = (clock * 1.5).sin() * 0.01;
                if away(0.5, 0.42 + nod, 0.11, 0.2) < 1.0 {
                    (150, 112, 152)
                } else if away(0.5, 1.02, 0.24, 0.36) < 1.0 {
                    (70, 150, 110)
                } else {
                    (110 + (y * 40.0) as u8, 124, 134)
                }
            }
            Self::Screen => {
                if in_box(0.12, 0.14, 0.5, 0.62) {
                    return Self::Window(2).paint((x - 0.12) / 0.5, (y - 0.14) / 0.62, at);
                }
                if in_box(0.55, 0.36, 0.36, 0.5) {
                    return Self::Window(3).paint((x - 0.55) / 0.36, (y - 0.36) / 0.5, at);
                }
                (60 + (y * 50.0) as u8, 150 - (x * 20.0) as u8, 118)
            }
            Self::Window(number) => {
                let tint = 110 + number * 9;
                if y < 0.07 {
                    return (205, 128, 128);
                }
                if in_box(0.05, 0.93, 0.9 * (clock * 0.1).fract(), 0.02) {
                    return (120, 170, 100);
                }
                if in_box(0.05, 0.14, 0.4, 0.5) {
                    return (130, tint, 255 - tint);
                }
                let is_line = in_box(0.52, 0.16, 0.4, 0.6) && (y * 14.0).fract() < 0.4;
                if is_line {
                    (90, 128, 128)
                } else {
                    (228, 128, 128)
                }
            }
        }
    }
}

fn draw(look: Look, (width, height): (usize, usize), at: f64) -> Picture {
    let mut made: *mut CVPixelBuffer = ptr::null_mut();
    // SAFETY: the pointer to write to is valid for the call.
    let status = unsafe {
        CVPixelBufferCreate(
            None,
            width,
            height,
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            None,
            NonNull::from(&mut made),
        )
    };
    let made = NonNull::new(made).filter(|_| status == 0);
    // SAFETY: a create function gives one reference to its caller.
    let buffer = unsafe { CFRetained::from_raw(made.expect("there is memory for a picture")) };
    let flash = is_flash(at);
    let paint = |x: usize, y: usize| match flash {
        true => FLASHED,
        false => look.paint(x as f64 / width as f64, y as f64 / height as f64, at),
    };
    let flags = CVPixelBufferLockFlags(0);
    // SAFETY: the buffer is new and nobody else has it. Every write stays inside its planes, which
    // are locked meanwhile.
    unsafe {
        CVPixelBufferLockBaseAddress(&buffer, flags);
        let luma = CVPixelBufferGetBaseAddressOfPlane(&buffer, 0).cast::<u8>();
        let chroma = CVPixelBufferGetBaseAddressOfPlane(&buffer, 1).cast::<u8>();
        let luma_row = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 0);
        let chroma_row = CVPixelBufferGetBytesPerRowOfPlane(&buffer, 1);
        for y in (0..height).step_by(2) {
            for x in (0..width).step_by(2) {
                let (light, blue, red) = paint(x, y);
                for place in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)] {
                    luma.add(place.1 * luma_row + place.0).write(light);
                }
                let pair = chroma.add(y / 2 * chroma_row + x);
                pair.write(blue);
                pair.add(1).write(red);
            }
        }
        CVPixelBufferUnlockBaseAddress(&buffer, flags);
    }
    Picture(buffer)
}
