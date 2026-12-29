//! A player with a clock and drawn pictures, without sound.

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use serde_json::json;
use uncut_core::Timeline;
use uncut_core::sound::{gain_of, master_gain, pan_gains, track_pan};
use uncut_model::{JsonField as _, Media, Project};
use uncut_ui::host::{
    EngineError, Levels, Pixels, Playback, PlayerEvent, PlayerStats, PlayheadTrack, Position, Rect,
    TellPlayer, View, ViewerView, WindowHost, WindowView,
};

use super::artwork::{Drawings, level_at};
use crate::host::{Screen, open_screen};

const TICK: Duration = Duration::from_micros(16_667);

const CEILING_DB: f64 = -1.0;
/// Speech and music are about this much quieter than their peaks.
const PEAK_OVER_LOUDNESS: f64 = 12.0;
const RMS_OF_PEAK: f32 = 0.4;

pub struct Clock(Arc<Shared>);

struct Shared {
    state: Mutex<State>,
    wakes: Condvar,
    drawings: Arc<Drawings>,
    screen: Screen,
    tell: TellPlayer,
}

#[derive(Default)]
struct State {
    timeline: Option<Arc<Timeline>>,
    end: f64,
    frame: f64,
    rate: f64,
    since: Option<Instant>,
    /// The rate to go on with after a drag of the playhead.
    held: Option<f64>,
    view: Option<View>,
    playhead: Option<PlayheadTrack>,
    shown: Option<Shown>,
    drawn: u64,
    loudness_db: f64,
}

#[derive(PartialEq)]
struct Shown {
    media: Option<String>,
    view: View,
    picture: Arc<Vec<u8>>,
}

impl State {
    fn fps(&self) -> f64 {
        self.timeline
            .as_ref()
            .map_or(30.0, |timeline| timeline.project().canvas.fps)
    }

    fn now(&self) -> f64 {
        let ran = self
            .since
            .map_or(0.0, |since| since.elapsed().as_secs_f64());
        (self.frame + ran * self.fps() * self.rate).clamp(0.0, self.end)
    }

    fn hold(&mut self) {
        self.frame = self.now();
        self.since = None;
        self.rate = 0.0;
    }

    fn position(&self) -> Position {
        Position {
            frame: self.now(),
            rate: self.rate,
            waiting: false,
        }
    }

    /// The media of the main track at the playhead.
    fn media(&self) -> Option<String> {
        let timeline = self.timeline.as_ref()?;
        let tracks = &timeline.project().tracks;
        let main = tracks.iter().position(|track| track.is_main())?;
        let last = (self.end - 1.0).max(0.0);
        let frame = self.now().floor().min(last);
        let starts = timeline.layout().starts(main);
        let mut items = tracks[main].items.iter().zip(starts);
        let shown = items.find(|(item, start)| **start <= frame && frame < **start + item.duration);
        shown.and_then(|(item, _)| item.media.clone())
    }

    /// What the drawn sound of the clips at the playhead adds up to.
    fn levels(&self) -> Option<Levels> {
        let timeline = self.timeline.as_ref().filter(|_| self.rate > 0.0)?;
        let project = timeline.project();
        let mut levels = Levels::default();
        for heard in timeline.audible_at(self.now().floor(), &HashMap::new()) {
            let Some(media) = &heard.item.media else {
                continue;
            };
            let peak = level_at(media, heard.source) * heard.gain;
            let track = levels.tracks.entry(heard.track.id.clone()).or_default();
            let sides = pan_gains(track_pan(&heard.track));
            for (side, gain) in sides.into_iter().enumerate() {
                track.peak[side] += (peak * gain) as f32;
                let master = peak * gain * master_gain(project) * gain_of(self.loudness_db);
                levels.master.peak[side] += master as f32;
            }
        }
        let loudest = levels.master.peak[0].max(levels.master.peak[1]);
        let over = f64::from(loudest) / gain_of(CEILING_DB);
        if over > 1.0 {
            levels.limiter_db = (-20.0 * over.log10()) as f32;
            levels.master.peak = levels.master.peak.map(|peak| peak / over as f32);
        }
        for loud in levels.tracks.values_mut().chain([&mut levels.master]) {
            loud.rms = loud.peak.map(|peak| peak * RMS_OF_PEAK);
        }
        let loudness = 20.0 * f64::from(loudest.max(0.001)).log10() - PEAK_OVER_LOUDNESS;
        levels.momentary_lufs = Some(loudness as f32);
        Some(levels)
    }

    fn place_playhead(&self) {
        let Some(track) = &self.playhead else { return };
        let x = track.origin + self.now().floor() * track.per_frame;
        let shows = x >= track.clip.x && x <= track.clip.x + track.clip.w;
        track.layer.place(shows.then_some(Rect {
            x,
            y: track.clip.y,
            w: 1.0,
            h: track.clip.h,
        }));
    }
}

impl Clock {
    pub fn new(drawings: Arc<Drawings>, screen: Screen, tell: TellPlayer) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            wakes: Condvar::new(),
            drawings,
            screen,
            tell,
        });
        let runs = Arc::downgrade(&shared);
        std::thread::spawn(move || run(&runs));
        Self(shared)
    }

    fn change(&self, change: impl FnOnce(&mut State)) {
        let position = {
            let mut state = self.0.lock();
            change(&mut state);
            state.place_playhead();
            self.0.draw(&mut state);
            state.position()
        };
        self.0.wakes.notify_all();
        (self.0.tell)(PlayerEvent::Moved(position));
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn draw(&self, state: &mut State) {
        let Some(view) = state.view else { return };
        let media = state.media();
        let is_same = state
            .shown
            .as_ref()
            .is_some_and(|shown| shown.media == media && shown.view == view);
        if is_same {
            return;
        }
        let height = view.picture.h.round() as u32;
        let scene = media
            .as_ref()
            .and_then(|media| self.drawings.scene(media, height));
        let picture = Arc::new(compose(view, scene.as_ref()));
        let (width, height) = view.layer;
        self.screen.show(width as usize, height as usize, &picture);
        state.drawn += 1;
        state.shown = Some(Shown {
            media,
            view,
            picture,
        });
    }

    fn step(&self) {
        let mut state = self.lock();
        state.place_playhead();
        self.draw(&mut state);
        let now = state.now();
        let is_over = (state.rate > 0.0 && now >= state.end) || (state.rate < 0.0 && now <= 0.0);
        if is_over {
            state.hold();
            let position = state.position();
            drop(state);
            (self.tell)(PlayerEvent::Moved(position));
        }
    }
}

fn run(shared: &Weak<Shared>) {
    while let Some(shared) = shared.upgrade() {
        let state = shared.lock();
        if state.rate == 0.0 {
            let rested = shared.wakes.wait_timeout(state, Duration::from_secs(5));
            drop(rested);
            continue;
        }
        drop(state);
        shared.step();
        drop(shared);
        std::thread::sleep(TICK);
    }
}

fn compose(view: View, scene: Option<&Pixels>) -> Vec<u8> {
    let (width, height) = (view.layer.0 as usize, view.layer.1 as usize);
    let ground = view.letterbox.map(|part| (part * 255.0).round() as u8);
    let mut layer = ground.repeat(width * height);
    let Some(scene) = scene else { return layer };
    let (left, top) = (view.picture.x as i64, view.picture.y as i64);
    for row in 0..scene.height as i64 {
        let y = top + row;
        if y < 0 || y >= height as i64 {
            continue;
        }
        let from = (-left).max(0);
        let until = i64::from(scene.width).min(width as i64 - left);
        if from >= until {
            break;
        }
        let source = (row * i64::from(scene.width)) as usize;
        let target = y as usize * width;
        let source = (source + from as usize) * 4..(source + until as usize) * 4;
        let start = (target + (left + from) as usize) * 4;
        layer[start..start + source.len()].copy_from_slice(&scene.bytes[source]);
    }
    layer
}

impl Playback for Clock {
    fn show(&self, timeline: Option<Arc<Timeline>>) {
        self.change(|state| {
            state.end = timeline.as_ref().map_or(0.0, end_of);
            if timeline.is_none() || state.timeline.is_none() {
                state.hold();
                state.frame = 0.0;
            }
            state.timeline = timeline;
            state.frame = state.frame.min(state.end);
        });
    }

    fn show_source(&self, media: &Media, fps: f64) {
        self.show(None);
        self.show(Some(film_of(media, fps)));
    }

    fn play(&self, rate: f64) {
        self.change(|state| {
            state.frame = state.now();
            let is_at_end = state.frame >= state.end && rate > 0.0;
            if is_at_end {
                state.frame = 0.0;
            }
            state.rate = if state.end > 0.0 { rate } else { 0.0 };
            state.since = Some(Instant::now());
        });
    }

    fn pause(&self) {
        self.change(|state| {
            state.hold();
            state.frame = state.frame.floor();
        });
    }

    fn seek(&self, frame: f64) {
        self.change(|state| {
            let runs = state.since.is_some();
            state.frame = frame.clamp(0.0, state.end);
            state.since = runs.then(Instant::now);
        });
    }

    fn scrub(&self, frame: f64) {
        self.change(|state| {
            let rate = state.rate;
            state.hold();
            state.held.get_or_insert(rate);
            state.frame = frame.clamp(0.0, state.end);
        });
    }

    fn end_scrub(&self) {
        let held = self.0.lock().held.take();
        if let Some(rate) = held.filter(|rate| *rate != 0.0) {
            self.play(rate);
        }
    }

    fn set_volume(&self, _: f32) {}

    fn set_loudness_gain(&self, db: f64) {
        self.0.lock().loudness_db = db;
    }

    fn open_viewer(
        &self,
        _: &dyn WindowHost,
        _: WindowView,
    ) -> Result<Box<dyn ViewerView>, EngineError> {
        open_screen(&self.0.screen)
    }

    fn stats(&self) -> PlayerStats {
        PlayerStats {
            drawn: self.0.lock().drawn,
            ..PlayerStats::default()
        }
    }

    fn position(&self) -> Position {
        self.0.lock().position()
    }

    fn levels(&self) -> Option<Levels> {
        self.0.lock().levels()
    }

    fn set_view(&self, view: View) {
        let mut state = self.0.lock();
        state.view = Some(view);
        self.0.draw(&mut state);
    }

    /// Drawings have no smaller copies.
    fn set_proxies(&self, _on: bool) {}

    fn set_playhead(&self, playhead: Option<PlayheadTrack>) {
        let mut state = self.0.lock();
        let before = std::mem::replace(&mut state.playhead, playhead);
        match &state.playhead {
            Some(_) => state.place_playhead(),
            None => {
                if let Some(track) = before {
                    track.layer.place(None);
                }
            }
        }
    }

    fn last_picture(&self) -> Option<Pixels> {
        let state = self.0.lock();
        let shown = state.shown.as_ref()?;
        Some(Pixels {
            width: shown.view.layer.0,
            height: shown.view.layer.1,
            bytes: shown.picture.clone(),
        })
    }
}

/// A project with only this media on its main track.
fn film_of(media: &Media, fps: f64) -> Arc<Timeline> {
    let frames = media.probe.as_ref().and_then(|probe| probe.frames);
    let project = json!({
        "format": "uncut/0", "name": "Source",
        "canvas": { "width": 1920, "height": 1080, "fps": fps },
        "media": [media.to_value()],
        "tracks": [{
            "id": "source", "name": "Source", "kind": "video", "role": "main",
            "items": [{
                "id": "source", "type": "clip", "media": media.id,
                "in": 0, "duration": frames.unwrap_or(150.0),
            }],
        }],
    });
    let project = Project::from_value(project).expect("a project of one clip");
    Arc::new(Timeline::new(&Arc::new(project)))
}

fn end_of(timeline: &Arc<Timeline>) -> f64 {
    let tracks = timeline.project().tracks.iter().enumerate();
    let ends = tracks.flat_map(|(index, track)| {
        let starts = timeline.layout().starts(index);
        track
            .items
            .iter()
            .zip(starts)
            .map(|(item, start)| start + item.duration)
    });
    ends.fold(0.0, f64::max)
}
