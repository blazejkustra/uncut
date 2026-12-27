//! The drawings of the graphics, made ahead of the pictures by several threads. A script draws the
//! same whichever moments it was asked for before, so each thread takes the next few pictures.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, unbounded};
use uncut_core::Timeline;
use uncut_media::Cancel;
use uncut_media::trouble;
use uncut_scene::Fonts;
use uncut_script::Patience;

use super::times::Times;
use crate::graphics::{Blur, Cue, Lists, Performer, Trouble, is_graphic};
use crate::{EngineError, MediaLibrary};

const THREADS: usize = 4;
/// Pictures a thread takes at once.
const STRETCH: u64 = 8;
/// Stretches that are drawn or being drawn ahead of the picture that is due.
const AHEAD: usize = THREADS + 2;
const CANCEL_CHECK: Duration = Duration::from_millis(100);

/// What the graphics of one picture draw, by item.
pub(super) type Drawn = Vec<(Cue, Result<Lists, Trouble>)>;

pub(super) struct Scripts {
    /// Those that show a graphic, the first one last.
    to_do: Vec<Range<u64>>,
    /// Stretches that were handed out and have not been used up.
    ahead: Vec<Range<u64>>,
    orders: Sender<Range<u64>>,
    drawn: Receiver<(u64, Drawn)>,
    ready: BTreeMap<u64, Drawn>,
}

#[derive(Clone)]
struct Score {
    timeline: Arc<Timeline>,
    times: Times,
    library: Arc<dyn MediaLibrary>,
    fonts: Arc<Fonts>,
    blur: Option<Blur>,
    cancel: Cancel,
}

impl Scripts {
    pub fn new(
        timeline: &Arc<Timeline>,
        times: Times,
        library: &Arc<dyn MediaLibrary>,
        fonts: &Arc<Fonts>,
        blur: Option<Blur>,
        cancel: &Cancel,
    ) -> Result<Self, EngineError> {
        let (orders, ordered) = unbounded();
        let (tell, drawn) = unbounded();
        let mut to_do = stretches(timeline, times);
        to_do.reverse();
        for _ in 0..THREADS.min(to_do.len()) {
            let score = Score {
                timeline: Arc::clone(timeline),
                times,
                library: Arc::clone(library),
                fonts: Arc::clone(fonts),
                blur,
                cancel: cancel.clone(),
            };
            let (ordered, tell) = (ordered.clone(), tell.clone());
            thread::Builder::new()
                .name("uncut-scripts".into())
                .spawn(move || score.play(&ordered, &tell))
                .map_err(|error| {
                    EngineError::Refused(format!(
                        "The graphics can't be drawn: {}.",
                        trouble::reason(&error)
                    ))
                })?;
        }
        Ok(Self {
            to_do,
            ahead: Vec::new(),
            orders,
            drawn,
            ready: BTreeMap::new(),
        })
    }

    /// Pictures are asked for in order, and some may be left out. Waits until the drawings of this one are there.
    pub fn of(&mut self, picture: u64, cancel: &Cancel) -> Result<Drawn, EngineError> {
        self.ahead.retain(|stretch| stretch.end > picture);
        while self.to_do.pop_if(|next| next.end <= picture).is_some() {}
        while self.ahead.len() < AHEAD
            && let Some(next) = self.to_do.pop()
        {
            // The threads live as long as this end of the channel does.
            let _ = self.orders.send(next.clone());
            self.ahead.push(next);
        }
        if !self.ahead.iter().any(|stretch| stretch.contains(&picture)) {
            return Ok(Drawn::new());
        }
        loop {
            if let Some(drawn) = self.ready.remove(&picture) {
                return Ok(drawn);
            }
            if cancel.is_cancelled() {
                return Err(EngineError::Cancelled);
            }
            match self.drawn.recv_timeout(CANCEL_CHECK) {
                Ok((picture, drawn)) => drop(self.ready.insert(picture, drawn)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    let message = "The graphics couldn't be drawn: their threads ended.";
                    return Err(EngineError::Refused(message.into()));
                }
            }
        }
    }
}

impl Score {
    fn play(self, orders: &Receiver<Range<u64>>, tell: &Sender<(u64, Drawn)>) {
        let library = Arc::clone(&self.library);
        let mut performer = Performer::new(library, Arc::clone(&self.fonts), Patience::Export);
        for picture in orders.iter().flatten() {
            let is_over = self.cancel.is_cancelled();
            if is_over
                || tell
                    .send((picture, self.draw(&mut performer, picture)))
                    .is_err()
            {
                return;
            }
        }
    }

    fn draw(&self, performer: &mut Performer, picture: u64) -> Drawn {
        let frame = self.times.frame_of(picture);
        let visuals = self.timeline.visuals_at(frame);
        let graphics = visuals.iter().filter(|visual| is_graphic(&visual.item));
        let drawn = graphics.map(|visual| {
            let cue = Cue::of(visual);
            let lists = performer.draw(self.timeline.project(), &cue, self.blur);
            (cue, lists)
        });
        drawn.collect()
    }
}

/// The pictures that show a graphic, a few at a time and in order.
fn stretches(timeline: &Timeline, times: Times) -> Vec<Range<u64>> {
    let playing = timeline.items_in(0.0..f64::INFINITY);
    let graphics = playing.iter().filter(|playing| is_graphic(&playing.item));
    let spans: Vec<_> = graphics.map(|playing| playing.frames.clone()).collect();
    if spans.is_empty() {
        return Vec::new();
    }
    let shows_one = |stretch: &Range<u64>| {
        let (first, last) = (
            times.frame_of(stretch.start),
            times.frame_of(stretch.end - 1),
        );
        spans
            .iter()
            .any(|span| span.start <= last && span.end >= first)
    };
    let stretch_from = |start: u64| start..(start + STRETCH).min(times.pictures);
    let all = (0..times.pictures).step_by(STRETCH as usize);
    all.map(stretch_from).filter(shows_one).collect()
}
