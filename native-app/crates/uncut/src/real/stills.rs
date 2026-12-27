//! Frames of the project drawn beside the player, as an export draws them.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use uncut_core::Timeline;
use uncut_engine::{EngineError, Grabber};
use uncut_media::tools::Tools;
use uncut_server::Footage;
use uncut_ui::host::{Grab, Pixels};

struct Ask {
    timeline: Arc<Timeline>,
    frame: f64,
    height: u32,
    answer: Sender<Option<Pixels>>,
}

/// Asks the thread that draws, which ends with this.
struct Stills(Sender<Ask>);

impl Grab for Stills {
    fn grab(&mut self, timeline: &Arc<Timeline>, frame: f64, height: u32) -> Option<Pixels> {
        let (answer, drawn) = mpsc::channel();
        let ask = Ask {
            timeline: timeline.clone(),
            frame,
            height,
            answer,
        };
        self.0.send(ask).ok()?;
        drawn.recv().ok()?
    }
}

/// A grabber stays on the thread that made it.
pub fn open(footage: &Footage) -> Option<Box<dyn Grab>> {
    let (ask, asked) = mpsc::channel();
    let footage = footage.clone();
    thread::Builder::new()
        .name("stills".to_string())
        .spawn(move || match grabber(&footage) {
            Ok(grabber) => draw(grabber, &asked),
            Err(error) => tracing::warn!("frames can't be drawn: {error}"),
        })
        .ok()?;
    Some(Box::new(Stills(ask)))
}

fn draw(mut grabber: Grabber, asked: &Receiver<Ask>) {
    for ask in asked {
        let still = still(&mut grabber, &ask);
        ask.answer.send(still).ok();
    }
}

fn still(grabber: &mut Grabber, ask: &Ask) -> Option<Pixels> {
    let canvas = &ask.timeline.project().canvas;
    let height = f64::from(ask.height).min(canvas.height);
    let width = (height * canvas.width / canvas.height).round();
    let size = (width as u32, height as u32);
    let picture = grabber
        .grab(&ask.timeline, ask.frame, size)
        .inspect_err(|error| tracing::warn!("frame {} can't be drawn: {error}", ask.frame))
        .ok()?;
    Some(pixels(picture.size, picture.rgba))
}

pub fn pixels((width, height): (u32, u32), rgba: Vec<u8>) -> Pixels {
    Pixels {
        width,
        height,
        bytes: Arc::new(rgba),
    }
}

pub fn grabber(footage: &Footage) -> Result<Grabber, EngineError> {
    let platform = uncut_mac::platform(Tools::from_environment())?;
    Grabber::new(platform, Arc::new(footage.clone()))
}
