use std::sync::{Arc, Mutex, PoisonError, Weak};

use uncut_audio::Level;
use uncut_core::Timeline;
use uncut_engine::{Platform, Player, Program};
use uncut_mac::KeepAwake;
use uncut_model::Media;
use uncut_protocol::{
    Client, Nothing, ProxyPhase, ProxyState, ProxyStates, Subscription, subscribe,
};
use uncut_ui::host::{
    EngineError, Levels, Loud, Pixels, Playback, PlayerEvent, PlayerStats, PlayheadTrack, Position,
    TellPlayer, View, ViewerView, WindowHost, WindowView,
};

use super::material::Material;

struct Engine {
    player: Player,
    footage: Arc<dyn Material>,
    _copies: Mutex<Subscription>,
}

/// Stands where the player should be, and says in the viewer why there is none.
struct Broken(EngineError);

/// What is told to the player from outside. It does nothing once the player is gone.
pub struct Notified(Weak<Engine>);

impl Notified {
    /// The levels of more sounds are known.
    pub fn levels_changed(&self) {
        if let Some(engine) = self.0.upgrade() {
            engine.player.levels_changed();
        }
    }

    pub fn footage_changed(&self) {
        if let Some(engine) = self.0.upgrade() {
            engine.player.footage_changed();
        }
    }
}

/// `follow` gets the player when it has started.
pub fn start(
    platform: Result<Platform, EngineError>,
    client: &Arc<dyn Client>,
    footage: Arc<dyn Material>,
    tell: TellPlayer,
    follow: impl FnOnce(Notified),
) -> Arc<dyn Playback> {
    let library = Arc::clone(&footage) as _;
    let tell = awake_while_it_plays(tell);
    let started = platform.and_then(|platform| Player::start(platform, library, tell));
    match started {
        Ok(player) => {
            let engine = Arc::new_cyclic(|engine| Engine {
                player,
                footage,
                _copies: Mutex::new(follow_copies(client, engine.clone())),
            });
            follow(Notified(Arc::downgrade(&engine)));
            engine
        }
        Err(error) => {
            tracing::error!("the player didn't start: {error}");
            Arc::new(Broken(error))
        }
    }
}

fn awake_while_it_plays(tell: TellPlayer) -> TellPlayer {
    let awake = Mutex::new(None);
    Arc::new(move |event| {
        if let PlayerEvent::Moved(position) = &event {
            let mut awake = awake.lock().unwrap_or_else(PoisonError::into_inner);
            if position.rate == 0.0 {
                *awake = None;
            } else {
                awake.get_or_insert_with(|| KeepAwake::with_display("Uncut is playing"));
            }
        }
        tell(event);
    })
}

/// The player looks again when another copy of the footage is finished.
fn follow_copies(client: &Arc<dyn Client>, engine: Weak<Engine>) -> Subscription {
    let known = Mutex::new(Vec::new());
    subscribe::<ProxyStates>(client, Nothing {}, move |states| {
        let mut finished: Vec<ProxyState> = states.unwrap_or_default();
        finished.retain(|copy| copy.phase == ProxyPhase::Done);
        let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
        if *known == finished {
            return;
        }
        *known = finished;
        if let Some(engine) = engine.upgrade() {
            engine.player.footage_changed();
        }
    })
}

fn loud(level: Level) -> Loud {
    Loud {
        peak: level.peak,
        rms: level.rms,
    }
}

impl Playback for Engine {
    fn show(&self, timeline: Option<Arc<Timeline>>) {
        self.player
            .show(timeline.map_or(Program::Nothing, Program::Timeline));
    }

    fn show_source(&self, media: &Media, fps: f64) {
        self.player.show(Program::Source {
            media: media.id.clone(),
            fps,
        });
    }

    fn play(&self, rate: f64) {
        self.player.play(rate);
    }

    fn pause(&self) {
        self.player.pause();
    }

    fn seek(&self, frame: f64) {
        self.player.seek(frame);
    }

    fn scrub(&self, frame: f64) {
        self.player.scrub(frame);
    }

    fn end_scrub(&self) {
        self.player.end_scrub();
    }

    fn set_volume(&self, volume: f32) {
        self.player.set_volume(volume);
    }

    fn set_loudness_gain(&self, db: f64) {
        self.player.set_loudness_gain(db);
    }

    fn position(&self) -> Position {
        self.player.position()
    }

    fn open_viewer(
        &self,
        host: &dyn WindowHost,
        window: WindowView,
    ) -> Result<Box<dyn ViewerView>, EngineError> {
        host.open_viewer(window, &self.player)
    }

    fn set_view(&self, view: View) {
        self.player.set_view(view);
    }

    fn set_proxies(&self, on: bool) {
        self.footage.set_uses_proxies(on);
    }

    fn set_playhead(&self, playhead: Option<PlayheadTrack>) {
        self.player.set_playhead(playhead);
    }

    fn levels(&self) -> Option<Levels> {
        if self.position().rate == 0.0 {
            return None;
        }
        let (master, tracks) = self.player.meters();
        let tracks = tracks.into_iter();
        Some(Levels {
            master: Loud {
                peak: master.peak,
                rms: master.rms,
            },
            limiter_db: master.reduction_db,
            momentary_lufs: master.momentary_lufs,
            tracks: tracks.map(|(id, level)| (id, loud(level))).collect(),
        })
    }

    fn stats(&self) -> PlayerStats {
        self.player.stats()
    }

    fn last_picture(&self) -> Option<Pixels> {
        let picture = self.player.last_picture()?;
        let (width, height) = picture.size;
        Some(Pixels {
            width,
            height,
            bytes: Arc::new(picture.rgba),
        })
    }
}

impl Playback for Broken {
    fn show(&self, _: Option<Arc<Timeline>>) {}

    fn show_source(&self, _: &Media, _: f64) {}

    fn play(&self, _: f64) {}

    fn pause(&self) {}

    fn seek(&self, _: f64) {}

    fn scrub(&self, _: f64) {}

    fn end_scrub(&self) {}

    fn set_volume(&self, _: f32) {}

    fn set_loudness_gain(&self, _: f64) {}

    fn position(&self) -> Position {
        Position::default()
    }

    fn open_viewer(
        &self,
        _: &dyn WindowHost,
        _: WindowView,
    ) -> Result<Box<dyn ViewerView>, EngineError> {
        Err(self.0.clone())
    }

    fn set_view(&self, _: View) {}

    fn set_proxies(&self, _: bool) {}

    fn set_playhead(&self, _: Option<PlayheadTrack>) {}

    fn levels(&self) -> Option<Levels> {
        None
    }

    fn stats(&self) -> PlayerStats {
        PlayerStats::default()
    }

    fn last_picture(&self) -> Option<Pixels> {
        None
    }
}
