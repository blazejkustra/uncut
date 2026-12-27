//! The screens and windows there are, and what they look like now.

use std::process;
use std::time::Duration;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_foundation::CGRect;
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCScreenshotManager, SCShareableContent, SCStreamConfiguration,
    SCWindow,
};
use uncut_media::capture::{Access, CaptureProblem, Right, Shot, Source, SourceKind};

use super::rights;

const LONGEST_ANSWER: Duration = Duration::from_secs(10);
/// Smaller windows are palettes and icons in the menu bar.
const LEAST_SIDE: f64 = 100.0;
const MOST_NAME: usize = 200;

/// Something the system hands to a callback, on its way to the thread that waits.
struct Handed<T>(T);

// SAFETY: only used for objects that never change after they are made.
unsafe impl<T> Send for Handed<T> {}

/// The parts of the desktop, also those that no list shows.
pub struct Desktop(Retained<SCShareableContent>);

impl Desktop {
    pub fn now(only_on_screen: bool) -> Result<Self, CaptureProblem> {
        if rights::access(Right::Screen) != Access::Allowed {
            return Err(CaptureProblem::NotAllowed(Right::Screen));
        }
        let (found, wait) = crossbeam_channel::bounded(1);
        let tell = RcBlock::new(
            move |content: *mut SCShareableContent, error: *mut NSError| {
                // SAFETY: the system passes objects that are alive for the call, or null.
                let answer = unsafe {
                    match (Retained::retain(content), error.as_ref()) {
                        (Some(content), _) => Ok(Handed(content)),
                        (None, error) => Err(problem_of(error)),
                    }
                };
                found.try_send(answer).ok();
            },
        );
        // SAFETY: the block may run on any thread.
        unsafe {
            SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
                true,
                only_on_screen,
                &tell,
            );
        }
        let answer = wait.recv_timeout(LONGEST_ANSWER);
        let slow = || CaptureProblem::Failed("macOS didn't list the screens and windows.".into());
        answer.map_err(|_| slow())?.map(|handed| Self(handed.0))
    }

    fn displays(&self) -> Vec<Retained<SCDisplay>> {
        // SAFETY: the content is alive.
        unsafe { self.0.displays() }.to_vec()
    }

    fn windows(&self) -> Vec<Retained<SCWindow>> {
        // SAFETY: the content is alive.
        unsafe { self.0.windows() }.to_vec()
    }

    /// What a take of a source sees. `left_out` are numbers of windows.
    pub fn filter(&self, source: &str, left_out: &[u32]) -> Option<Retained<SCContentFilter>> {
        let (kind, number) = parse(source)?;
        let new = SCContentFilter::alloc();
        // SAFETY: the display and the windows come from the content, which is alive.
        unsafe {
            if kind == SourceKind::Window {
                let windows = self.windows();
                let window = windows.iter().find(|window| window.windowID() == number)?;
                return Some(SCContentFilter::initWithDesktopIndependentWindow(
                    new, window,
                ));
            }
            let displays = self.displays();
            let display = displays.iter().find(|it| it.displayID() == number)?;
            let hidden = self.windows();
            let hidden = hidden.into_iter();
            let hidden: Vec<_> = hidden
                .filter(|window| left_out.contains(&window.windowID()))
                .collect();
            Some(SCContentFilter::initWithDisplay_excludingWindows(
                new,
                display,
                &NSArray::from_retained_slice(&hidden),
            ))
        }
    }

    /// Some filter that sees a screen, for a recording of sound alone.
    pub fn any_screen(&self) -> Option<Retained<SCContentFilter>> {
        let displays = self.displays();
        // SAFETY: the display comes from the content, which is alive.
        let first = unsafe { displays.first()?.displayID() };
        self.filter(&screen_id(first), &[])
    }
}

pub fn problem_of(error: Option<&NSError>) -> CaptureProblem {
    const USER_DECLINED: isize = -3801;
    match error {
        Some(error) if error.code() == USER_DECLINED => CaptureProblem::NotAllowed(Right::Screen),
        Some(error) => CaptureProblem::Failed(error.localizedDescription().to_string()),
        None => CaptureProblem::Failed("macOS didn't say why.".into()),
    }
}

fn screen_id(number: u32) -> String {
    format!("screen:{number}")
}

fn parse(id: &str) -> Option<(SourceKind, u32)> {
    let (kind, number) = id.split_once(':')?;
    let kind = match kind {
        "screen" => SourceKind::Screen,
        "window" => SourceKind::Window,
        _ => return None,
    };
    Some((kind, number.parse().ok()?))
}

fn place_of(frame: CGRect) -> [f64; 4] {
    let (at, size) = (frame.origin, frame.size);
    [at.x, at.y, size.width, size.height]
}

pub fn list() -> Result<Vec<Source>, CaptureProblem> {
    let desktop = Desktop::now(true)?;
    let screens = desktop.displays().into_iter().enumerate();
    let screens = screens.map(|(index, display)| {
        // SAFETY: the display is alive.
        let (number, frame) = unsafe { (display.displayID(), display.frame()) };
        Source {
            id: screen_id(number),
            kind: SourceKind::Screen,
            name: format!("Screen {}", index + 1),
            app: None,
            place: place_of(frame),
        }
    });
    let windows = desktop.windows();
    let windows = windows.iter().filter_map(|window| described(window));
    Ok(screens.chain(windows).collect())
}

/// None for what nobody would call a window.
fn described(window: &SCWindow) -> Option<Source> {
    // SAFETY: the window and its app are alive.
    let (number, frame, title, app, layer) = unsafe {
        let app = window.owningApplication()?;
        (
            window.windowID(),
            window.frame(),
            window.title().map(|title| title.to_string()),
            app,
            window.windowLayer(),
        )
    };
    // SAFETY: as above.
    let (app, process) = unsafe { (app.applicationName().to_string(), app.processID()) };
    let is_small = frame.size.width < LEAST_SIDE || frame.size.height < LEAST_SIDE;
    let is_nameless = title.as_ref().is_none_or(String::is_empty);
    let is_ours = process.cast_unsigned() == process::id();
    if layer != 0 || is_small || app.is_empty() || is_nameless && is_ours {
        return None;
    }
    let title = title.filter(|title| !title.is_empty());
    Some(Source {
        id: format!("window:{number}"),
        kind: SourceKind::Window,
        name: title
            .unwrap_or_else(|| app.clone())
            .chars()
            .take(MOST_NAME)
            .collect(),
        app: Some(app),
        place: place_of(frame),
    })
}

/// The pixels of what a filter sees.
pub fn size_of(filter: &SCContentFilter) -> (f64, f64) {
    // SAFETY: the filter is alive.
    unsafe {
        let scale = f64::from(filter.pointPixelScale());
        let size = filter.contentRect().size;
        (size.width * scale, size.height * scale)
    }
}

/// Inside `most`, in even numbers, in the shape it has.
pub fn fitted((width, height): (f64, f64), most: (u32, u32)) -> (usize, usize) {
    let part = (f64::from(most.0) / width)
        .min(f64::from(most.1) / height)
        .min(1.0);
    let even = |side: f64| ((side * part / 2.0).round() as usize * 2).max(2);
    (even(width), even(height))
}

pub fn shot(source: &str, most: (u32, u32)) -> Option<Shot> {
    let filter = Desktop::now(false).ok()?.filter(source, &[])?;
    let (width, height) = fitted(size_of(&filter), most);
    let (taken, wait) = crossbeam_channel::bounded(1);
    let tell = RcBlock::new(move |image: *mut CGImage, _: *mut NSError| {
        // SAFETY: the system passes an image that is alive for the call, or null.
        let image = unsafe { image.as_ref() };
        let shot = image.and_then(|image| {
            let width = CGImage::width(Some(image)) as u32;
            let height = CGImage::height(Some(image)) as u32;
            let plane = crate::still::pixels(image, (width, height)).ok()?;
            Some(Shot {
                width,
                height,
                bytes: plane.bytes.to_vec(),
            })
        });
        taken.try_send(shot).ok();
    });
    // SAFETY: the filter and the settings are alive, and the block may run on any thread.
    unsafe {
        let settings = SCStreamConfiguration::new();
        settings.setWidth(width);
        settings.setHeight(height);
        settings.setShowsCursor(false);
        settings.setIgnoreShadowsSingleWindow(true);
        SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(
            &filter,
            &settings,
            Some(&tell),
        );
    }
    wait.recv_timeout(LONGEST_ANSWER).ok()?
}
