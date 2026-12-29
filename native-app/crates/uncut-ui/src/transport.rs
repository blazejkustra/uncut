//! Playback as the window shows it. The player keeps the time and moves the picture and the
//! playhead; the interface only follows with the numbers.

mod source;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, Entity, EventEmitter, Task, Window};
use tokio::sync::mpsc;
use uncut_core::Timeline;
use uncut_model::{Id, Media};

use crate::host::{
    MakePlayer, Playback, PlayerEvent, Playhead, PlayheadTrack, Position, Rect, View,
};
use crate::parts::{Popups, Toast};
use crate::preferences::{on_preferences, preferences};

use self::source::Marks;
pub use self::source::Source;

/// How often the time is written while it plays.
const TICK: Duration = Duration::from_millis(100);

pub struct Transport {
    player: Arc<dyn Playback>,
    position: Position,
    timeline: Option<Arc<Timeline>>,
    end: f64,
    ticks: Option<Task<()>>,
    playhead: Option<Arc<dyn Playhead>>,
    place: Option<(f64, f64, Rect)>,
    /// Where the playhead stays while the preview shows the frame under the pointer.
    home: Option<f64>,
    volume: f32,
    /// The volume from before it was muted.
    heard_at: f32,
    /// What brings the timeline's mix to its target.
    gain_db: f64,
    source: Option<Source>,
    /// Of every media that was in the viewer since the project was opened.
    marks: BTreeMap<Id, Marks>,
    /// The media under the pointer in the library.
    pointed: Option<Arc<Media>>,
    /// Why media can't be shown or heard, by their ids.
    troubles: BTreeMap<Id, String>,
}

/// The position moved by a jump and wants to be seen.
pub struct Jumped;

impl EventEmitter<Jumped> for Transport {}

/// Why a mark wasn't set, or what became of the other one.
pub struct Said(pub &'static str);

impl EventEmitter<Said> for Transport {}

const FASTEST: f64 = 8.0;

/// Redraws the view when the playhead rests at another frame. While it plays, values with keys
/// would need every frame, and nobody reads them then.
pub fn redraw_when_still<V: 'static>(transport: &Entity<Transport>, cx: &mut Context<V>) {
    let mut seen = None;
    cx.observe(transport, move |_, transport, cx| {
        let transport = transport.read(cx);
        let now = Some(transport.frame());
        if !transport.is_playing() && now != seen {
            seen = now;
            cx.notify();
        }
    })
    .detach();
}

impl Transport {
    pub fn new(
        player: MakePlayer,
        playhead: Option<Arc<dyn Playhead>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (send, mut receive) = mpsc::unbounded_channel();
        let player = player(Arc::new(move |event| {
            send.send(event).ok();
        }));
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = receive.recv().await {
                let taken = this.update_in(cx, |this, window, cx| this.take(event, window, cx));
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        player.set_proxies(preferences(cx).uses_proxies);
        on_preferences(cx, |this, cx| {
            this.player.set_proxies(preferences(cx).uses_proxies);
        });
        Self {
            player,
            position: Position::default(),
            timeline: None,
            end: 0.0,
            ticks: None,
            playhead,
            place: None,
            home: None,
            volume: 1.0,
            heard_at: 1.0,
            gain_db: 0.0,
            source: None,
            marks: BTreeMap::new(),
            pointed: None,
            troubles: BTreeMap::new(),
        }
    }

    fn take(&mut self, event: PlayerEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PlayerEvent::Moved(_) => self.read(cx),
            PlayerEvent::Media { media, error } => {
                let why = match error.code() {
                    "not-found" => "the file is missing".to_string(),
                    "unreadable" | "decoder" => "the file is damaged".to_string(),
                    _ => error.to_string(),
                };
                self.troubles.insert(media, why);
                cx.notify();
            }
            PlayerEvent::Graphic { item, message } => {
                self.troubles.insert(item, message);
                cx.notify();
            }
            PlayerEvent::Failed(message) => window.defer(cx, move |window, cx| {
                Popups::toast(Toast::error(message), window, cx);
            }),
        }
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let position = self.player.position();
        let is_news = position != self.position;
        self.position = position;
        if is_news {
            cx.notify();
        }
        match self.runs() {
            true => self.tick(cx),
            false => self.ticks = None,
        }
    }

    /// Reads the time now and then while it runs. The pictures don't wait for this.
    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.ticks.is_some() {
            return;
        }
        self.ticks = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, Self::read).is_err() {
                    return;
                }
            }
        }));
    }

    pub fn show(&mut self, timeline: Option<Arc<Timeline>>, end: f64, cx: &mut Context<Self>) {
        if timeline.is_none() {
            self.troubles.clear();
        }
        self.end = end;
        self.timeline.clone_from(&timeline);
        self.forget_lost_source();
        if self.source.is_none() {
            self.player.show(timeline);
        }
        self.read(cx);
        cx.notify();
    }

    /// Draws the same edit again, because files it is drawn with changed.
    pub fn show_again(&mut self, cx: &mut Context<Self>) {
        if let Some(timeline) = &self.timeline {
            let again = Timeline::new(timeline.project());
            self.show(Some(Arc::new(again)), self.end, cx);
        }
    }

    pub fn timeline(&self) -> Option<&Arc<Timeline>> {
        self.timeline.as_ref()
    }

    /// What the player said about a media or a graphic it couldn't use.
    pub fn trouble(&self, id: &str) -> Option<&str> {
        self.troubles.get(id).map(String::as_str)
    }

    /// Asks again for media that changed.
    pub fn forget_troubles(&mut self, cx: &mut Context<Self>) {
        self.troubles.clear();
        self.player.show(self.timeline.clone());
        cx.notify();
    }

    /// Where the timeline's playhead is.
    pub fn frame(&self) -> f64 {
        let waits = self.source.as_ref().map(|source| source.home);
        waits.or(self.home).unwrap_or(self.position.frame).floor()
    }

    /// The frame under the pointer that the preview shows in place of the playhead's.
    pub fn skimmed(&self) -> Option<f64> {
        self.home.map(|_| self.position.frame.floor())
    }

    /// Shows a frame without moving the playhead. None goes back to it.
    pub fn skim(&mut self, frame: Option<f64>, cx: &mut Context<Self>) {
        match (frame, self.home) {
            _ if self.source.is_some() => return,
            (Some(frame), None) => {
                self.home = Some(self.position.frame);
                self.player.set_playhead(None);
                self.player.scrub(frame);
            }
            (Some(frame), Some(_)) if self.position.frame != frame => self.player.scrub(frame),
            (None, Some(home)) => {
                self.leave_skimming();
                self.player.seek(home);
            }
            _ => return,
        }
        self.read(cx);
        cx.notify();
    }

    fn leave_skimming(&mut self) {
        if self.home.take().is_some() {
            self.player.end_scrub();
            self.send_place();
        }
    }

    pub fn fps(&self) -> f64 {
        let timeline = self.timeline.as_ref();
        timeline.map_or(30.0, |timeline| timeline.project().canvas.fps)
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    pub fn set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.volume = volume.clamp(0.0, 1.0);
        self.player.set_volume(self.volume);
        cx.notify();
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let next = match self.volume > 0.0 {
            true => 0.0,
            false => self.heard_at,
        };
        let before = self.volume;
        self.set_volume(next, cx);
        if before > 0.0 {
            self.heard_at = before;
        }
    }

    pub fn end(&self) -> f64 {
        self.end
    }

    pub fn rate(&self) -> f64 {
        self.position.rate
    }

    /// Whether the timeline plays.
    pub fn is_playing(&self) -> bool {
        self.source.is_none() && self.runs()
    }

    /// Whether the timeline or the media in the viewer plays.
    pub fn runs(&self) -> bool {
        self.position.rate != 0.0
    }

    /// Of the timeline this very moment. `frame` is as old as the last tick.
    pub fn position(&self) -> Position {
        match &self.source {
            None => self.player.position(),
            Some(source) => Position {
                frame: source.home,
                rate: 0.0,
                waiting: false,
            },
        }
    }

    pub fn set_loudness_gain(&mut self, db: f64) {
        self.gain_db = db;
        if self.source.is_none() {
            self.player.set_loudness_gain(db);
        }
    }

    pub fn is_waiting(&self) -> bool {
        self.position.waiting
    }

    pub fn player(&self) -> &Arc<dyn Playback> {
        &self.player
    }

    /// Plays from the frame that shows, or pauses.
    pub fn toggle(&mut self, cx: &mut Context<Self>) {
        self.close_source(cx);
        self.play_or_pause();
    }

    fn play_or_pause(&mut self) {
        self.leave_skimming();
        match self.runs() {
            true => self.player.pause(),
            false => self.player.play(1.0),
        }
    }

    pub fn pause(&self) {
        self.player.pause();
    }

    /// Playing that way already goes twice as fast.
    pub fn shuttle(&mut self, direction: f64) {
        self.leave_skimming();
        let rate = self.position.rate;
        let next = match rate * direction > 0.0 {
            true => (rate * 2.0).clamp(-FASTEST, FASTEST),
            false => direction,
        };
        self.player.play(next);
    }

    pub fn seek(&mut self, frame: f64, cx: &mut Context<Self>) {
        self.move_to(frame, false, cx);
        cx.emit(Jumped);
    }

    /// Follows a drag, until `end_scrub`.
    pub fn scrub(&mut self, frame: f64, cx: &mut Context<Self>) {
        self.move_to(frame, true, cx);
    }

    pub fn end_scrub(&mut self, cx: &mut Context<Self>) {
        self.player.end_scrub();
        self.read(cx);
    }

    fn move_to(&mut self, frame: f64, is_drag: bool, cx: &mut Context<Self>) {
        self.close_source(cx);
        self.leave_skimming();
        let frame = frame.round().clamp(0.0, self.end);
        match is_drag {
            true => self.player.scrub(frame),
            false => self.player.seek(frame),
        }
        self.read(cx);
    }

    pub fn set_view(&self, view: View) {
        self.player.set_view(view);
    }

    /// Tells the player where the line goes, when that changed: the points at frame 0 and per
    /// frame, and where it may show.
    pub fn place_playhead(&mut self, place: Option<(f64, f64, Rect)>) {
        if place == self.place {
            return;
        }
        self.place = place;
        if !self.shows_other() {
            self.send_place();
        }
    }

    /// The viewer shows something else than the frame at the timeline's playhead.
    pub fn shows_other(&self) -> bool {
        self.home.is_some() || self.source.is_some()
    }

    fn send_place(&self) {
        let track = self.playhead.clone().zip(self.place);
        let track = track.map(|(layer, (origin, per_frame, clip))| PlayheadTrack {
            layer,
            origin,
            per_frame,
            clip,
        });
        self.player.set_playhead(track);
    }

    pub fn place(&self) -> Option<(f64, f64, Rect)> {
        self.place
    }
}
