use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{
    Bounds, ContentMask, Context, Entity, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, Task, Window, canvas, div, fill, point, px, size,
};

use super::{Placed, Source};
use crate::desk::Models;
use crate::host::Loud;
use crate::layout::ViewKind;
use crate::number::with_unit;
use crate::parts::{Look as _, level_y, words};
use crate::theme;

/// The meters move this often. It is enough for the eye and leaves the picture its time.
const TICK: Duration = Duration::from_millis(33);
/// How fast a level falls, in decibels per second.
const FALLS: f64 = 40.0;
const FLOOR: f64 = -60.0;
/// A level at the most a file holds stays marked this long.
const MARKED_FOR: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bars {
    /// The peaks.
    pub db: [f64; 2],
    pub rms_db: [f64; 2],
    over: Option<Instant>,
}

impl Default for Bars {
    fn default() -> Self {
        Self {
            db: [FLOOR; 2],
            rms_db: [FLOOR; 2],
            over: None,
        }
    }
}

fn decibels(peak: f32) -> f64 {
    (20.0 * f64::from(peak).log10()).max(FLOOR)
}

impl Bars {
    /// Jumps up to a louder level and falls slowly to a quieter one.
    fn follow(&mut self, loud: Loud, fell: f64, now: Instant) {
        let sides = [(&mut self.db, loud.peak), (&mut self.rms_db, loud.rms)];
        for (shown, level) in sides {
            for (shown, level) in shown.iter_mut().zip(level) {
                *shown = decibels(level).max(*shown - fell).max(FLOOR);
            }
        }
        if loud.peak.iter().any(|peak| *peak >= 1.0) {
            self.over = Some(now);
        }
        self.over = self.over.filter(|at| now - *at < MARKED_FOR);
    }

    fn rests(&self) -> bool {
        self.over.is_none() && self.db == [FLOOR; 2] && self.rms_db == [FLOOR; 2]
    }
}

/// Reads the levels while something plays, and rests when nothing does.
pub struct Gauge {
    models: Models,
    pub bars: HashMap<Source, Bars>,
    pub limiter_db: f64,
    pub lufs: Option<f32>,
    ticks: Option<Task<()>>,
    last: Option<Instant>,
}

impl Gauge {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.transport, |this, _, cx| this.wake(cx))
            .detach();
        cx.observe(&models.stage, |this, _, cx| this.wake(cx))
            .detach();
        Self {
            models,
            bars: HashMap::new(),
            limiter_db: 0.0,
            lufs: None,
            ticks: None,
            last: None,
        }
    }

    fn is_seen(&self, cx: &Context<Self>) -> bool {
        let desk = self.models.desk.read(cx);
        self.models.stage.read(cx).shows_mixer
            && desk.shape().timeline
            && desk.view() != ViewKind::Chat
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        let is_playing = self.models.transport.read(cx).is_playing();
        if self.ticks.is_some() || !is_playing || !self.is_seen(cx) {
            return;
        }
        self.last = None;
        self.ticks = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let goes_on = this.update(cx, |this, cx| this.tick(cx));
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    fn tick(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let since = self.last.replace(now).map_or(TICK, |last| now - last);
        let transport = self.models.transport.read(cx);
        let is_playing = transport.is_playing();
        let levels = transport.player().levels().unwrap_or_default();
        let fell = FALLS * since.as_secs_f64();
        let mut heard = levels.tracks;
        self.bars.entry(Source::Master).or_default();
        for id in heard.keys() {
            self.bars.entry(Source::Track(id.clone())).or_default();
        }
        for (source, bars) in &mut self.bars {
            let loud = match source {
                Source::Master => levels.master,
                Source::Track(id) => heard.remove(id).unwrap_or_default(),
            };
            bars.follow(loud, fell, now);
        }
        self.limiter_db = f64::from(levels.limiter_db);
        self.lufs = levels.momentary_lufs;
        cx.notify();
        let goes_on = self.is_seen(cx) && (is_playing || !self.bars.values().all(Bars::rests));
        if !goes_on {
            self.ticks = None;
            self.bars.clear();
        }
        goes_on
    }
}

/// Draws the levels into the places the strips left for them.
pub struct Meters {
    gauge: Entity<Gauge>,
    places: Placed,
}

impl Meters {
    pub fn new(gauge: Entity<Gauge>, places: Placed, cx: &mut Context<Self>) -> Self {
        cx.observe(&gauge, |_, _, cx| cx.notify()).detach();
        Self { gauge, places }
    }
}

/// The peak, above the level over a short time.
const PEAK: gpui::Rgba = theme::faded(0x4cc38a, 0.45);
const BAR: f32 = 4.0;
/// Beside the volume of the master, from the lower right corner.
const LOUDNESS: (f32, f32) = (88.0, 14.0);
/// How far down the limiter's own bar reaches.
const LIMITED: f64 = 12.0;

fn paint_bars(place: Bounds<Pixels>, bars: Bars, window: &mut Window) {
    let bottom = level_y(place, FLOOR);
    let top = level_y(place, 12.0);
    for (index, db) in bars.db.into_iter().enumerate() {
        let left = place.left() + px((BAR + 2.0) * index as f32);
        let column = |from: Pixels, to: Pixels| {
            Bounds::from_corners(point(left, from), point(left + px(BAR), to))
        };
        let ground = theme::faded(0xffffff, 0.08);
        window.paint_quad(fill(column(top, bottom), ground).corner_radii(px(1.5)));
        if db > FLOOR {
            let level = column(level_y(place, db), bottom);
            window.paint_quad(fill(level, PEAK).corner_radii(px(1.5)));
            let rms = column(level_y(place, bars.rms_db[index]), bottom);
            window.paint_quad(fill(rms, theme::OK).corner_radii(px(1.5)));
        }
        if bars.over.is_some() {
            let light = column(top, top + px(6.0));
            window.paint_quad(fill(light, theme::ERROR).corner_radii(px(1.5)));
        }
    }
}

fn paint_limiter(place: Bounds<Pixels>, down: f64, window: &mut Window) {
    let left = place.left() + px((BAR + 2.0) * 2.0 + 4.0);
    let (top, bottom) = (level_y(place, 12.0), level_y(place, FLOOR));
    let ground = Bounds::from_corners(point(left, top), point(left + px(BAR), bottom));
    window.paint_quad(fill(ground, theme::faded(0xffffff, 0.08)).corner_radii(px(1.5)));
    let part = (-down / LIMITED).clamp(0.0, 1.0) as f32;
    if part > 0.0 {
        let bar = Bounds::new(point(left, top), size(px(BAR), (bottom - top) * part));
        window.paint_quad(fill(bar, theme::ACCENT).corner_radii(px(1.5)));
    }
}

impl Render for Meters {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gauge = self.gauge.read(cx);
        let (bars, limiter) = (gauge.bars.clone(), gauge.limiter_db);
        let places = self.places.clone();
        let loudness = gauge.lufs.map(|now| {
            let now = with_unit(f64::from(now), 0.1, "LUFS");
            words(now, theme::SMALL, theme::TEXT_3)
                .figures()
                .absolute()
                .right(px(LOUDNESS.0))
                .bottom(px(LOUDNESS.1))
        });
        let bars = canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                for (source, (place, seen_in)) in &places.borrow().meters {
                    let now = bars.get(source).copied().unwrap_or_default();
                    let mask = ContentMask { bounds: *seen_in };
                    window.with_content_mask(Some(mask), |window| {
                        paint_bars(*place, now, window);
                        if *source == Source::Master {
                            paint_limiter(*place, limiter, window);
                        }
                    });
                }
            },
        );
        div().size_full().child(bars.size_full()).children(loudness)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peaks(peak: [f32; 2]) -> Loud {
        Loud {
            peak,
            rms: peak.map(|peak| peak / 2.0),
        }
    }

    #[test]
    fn a_level_jumps_up_and_falls_slowly() {
        let now = Instant::now();
        let mut bars = Bars::default();
        bars.follow(peaks([0.5, 0.0]), 1.0, now);
        assert!((bars.db[0] + 6.02).abs() < 0.01 && bars.db[1] == FLOOR);
        assert!((bars.rms_db[0] + 12.04).abs() < 0.01);
        bars.follow(peaks([0.0, 0.0]), 1.0, now);
        assert!((bars.db[0] + 7.02).abs() < 0.01);
        assert!(!bars.rests());
        bars.follow(peaks([0.0, 0.0]), 60.0, now);
        assert!(bars.rests());
    }

    #[test]
    fn a_peak_at_the_most_a_file_holds_stays_marked_for_a_while() {
        let now = Instant::now();
        let mut bars = Bars::default();
        bars.follow(peaks([1.2, 0.1]), 1.0, now);
        bars.follow(peaks([0.1, 0.1]), 1.0, now + MARKED_FOR / 2);
        assert!(bars.over.is_some());
        bars.follow(peaks([0.1, 0.1]), 1.0, now + MARKED_FOR);
        assert!(bars.over.is_none());
    }
}
