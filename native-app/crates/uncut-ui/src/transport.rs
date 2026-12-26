//! Playback as the window shows it. The player keeps the time.

use std::sync::Arc;

use gpui::{Context, Entity, EventEmitter, Window};
use tokio::sync::mpsc;
use uncut_core::Timeline;

use crate::host::{MakePlayer, Player, PlayerEvent, Playhead, PlayheadTrack, Position, Rect, View};
use crate::parts::{Popups, Toast};
use crate::preferences::{on_preferences, preferences};

pub struct Transport {
    player: Arc<dyn Player>,
    position: Position,
    end: f64,
    fps: f64,
    is_ticking: bool,
    playhead: Option<Arc<dyn Playhead>>,
    place: Option<(f64, f64, Rect)>,
}

/// The position moved by a jump and wants to be seen.
pub struct Jumped;

impl EventEmitter<Jumped> for Transport {}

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
        let player = player(Box::new(move |event| {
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
            end: 0.0,
            fps: 30.0,
            is_ticking: false,
            playhead,
            place: None,
        }
    }

    fn take(&mut self, event: PlayerEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PlayerEvent::Moved(position) => {
                self.position = position;
                self.tick(window, cx);
                cx.notify();
            }
            PlayerEvent::Failed(message) => window.defer(cx, move |window, cx| {
                Popups::toast(Toast::error(message), window, cx);
            }),
        }
    }

    /// Reads the time in every drawn frame while it runs.
    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_ticking || !self.is_playing() {
            return;
        }
        self.is_ticking = true;
        cx.on_next_frame(window, |this, window, cx| {
            this.is_ticking = false;
            this.position = this.player.position();
            this.tick(window, cx);
            cx.notify();
        });
    }

    pub fn show(&mut self, timeline: Option<Arc<Timeline>>, end: f64, cx: &mut Context<Self>) {
        self.fps = timeline
            .as_ref()
            .map_or(30.0, |timeline| timeline.project().canvas.fps);
        self.end = end;
        self.player.show(timeline);
        self.position = self.player.position();
        cx.notify();
    }

    pub fn frame(&self) -> f64 {
        self.position.frame.floor()
    }

    pub fn fps(&self) -> f64 {
        self.fps
    }

    pub fn end(&self) -> f64 {
        self.end
    }

    pub fn rate(&self) -> f64 {
        self.position.rate
    }

    pub fn is_playing(&self) -> bool {
        self.position.rate != 0.0
    }

    pub fn is_waiting(&self) -> bool {
        self.position.waiting
    }

    pub fn player(&self) -> &Arc<dyn Player> {
        &self.player
    }

    pub fn toggle(&self) {
        match self.is_playing() {
            true => self.player.pause(),
            false => self.player.play(1.0),
        }
    }

    pub fn pause(&self) {
        self.player.pause();
    }

    /// Playing that way already goes twice as fast.
    pub fn shuttle(&self, direction: f64) {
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

    pub fn scrub(&mut self, frame: f64, cx: &mut Context<Self>) {
        self.move_to(frame, true, cx);
    }

    fn move_to(&mut self, frame: f64, is_drag: bool, cx: &mut Context<Self>) {
        let frame = frame.round().clamp(0.0, self.end);
        match is_drag {
            true => self.player.scrub(frame),
            false => self.player.seek(frame),
        }
        self.position = Position {
            frame,
            rate: 0.0,
            waiting: false,
        };
        cx.notify();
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
        let track = self.playhead.clone().zip(place);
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
