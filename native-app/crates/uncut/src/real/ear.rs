//! Plays a sound of the library beside the player, before it is in the project.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use serde_json::json;
use uncut_audio::{HostTime, LiveMix, RATE, SoundEvent};
use uncut_core::Timeline;
use uncut_mac::sound::SystemOutput;
use uncut_media::tools::Tools;
use uncut_media::{Cancel, MediaAddress, MediaFile, peaks};
use uncut_model::{JsonField as _, Project};
use uncut_ui::host::{Ear, Hearing, TellHearing};

use super::material::Material;

const FPS: f64 = 30.0;
/// ffmpeg starts and the first of the sound is mixed.
const READY_WITHIN: Duration = Duration::from_secs(10);
const TICK: Duration = Duration::from_millis(20);
const UNREADABLE: &str = "This sound can't be read.";

pub struct Speaker(Arc<Shared>);

struct Shared {
    sounds: Arc<dyn Material>,
    tools: Tools,
    is_muted: bool,
    mix: OnceLock<LiveMix>,
    tape: Arc<Mutex<Option<Tape>>>,
    /// Counts up with every sound that starts or stops. What began under an older number ends
    /// without a word.
    turn: AtomicU64,
}

struct Tape {
    file: Arc<MediaFile>,
    ready: Sender<Result<(), String>>,
}

fn locked(tape: &Mutex<Option<Tape>>) -> MutexGuard<'_, Option<Tape>> {
    tape.lock().unwrap_or_else(PoisonError::into_inner)
}

fn timeline_of(media: &str, seconds: f64) -> Option<Arc<Timeline>> {
    let length = (seconds * FPS).ceil().max(1.0);
    let project = json!({
        "format": "uncut@1",
        "name": "heard",
        "canvas": { "width": 16, "height": 16, "fps": FPS },
        "media": [{ "id": media, "kind": "audio", "name": media, "path": media,
            "probe": { "frames": length, "hasAudio": true } }],
        "tracks": [{ "id": "sound", "kind": "audio", "name": "sound", "items": [{
            "id": "sound", "type": "audio", "media": media, "in": 0, "start": 0,
            "duration": length,
        }] }],
    });
    let project = Project::from_value(project)
        .inspect_err(|error| tracing::error!("a sound's timeline is wrong: {error}"))
        .ok()?;
    Some(Arc::new(Timeline::new(&Arc::new(project))))
}

impl Shared {
    fn mix(&self) -> &LiveMix {
        self.mix.get_or_init(|| {
            let (played, told) = (Arc::clone(&self.tape), Arc::clone(&self.tape));
            let open = move |_: &_, _| match &*locked(&played) {
                Some(tape) => tape.file.sound(),
                None => Ok(None),
            };
            let device = match self.is_muted {
                true => SystemOutput::muted,
                false => SystemOutput::default,
            };
            let tell = move |event| {
                let news = match event {
                    SoundEvent::Ready(_) => Ok(()),
                    SoundEvent::Failed(_, error) => Err(error.to_string()),
                    SoundEvent::Device(_) => return,
                };
                if let Some(tape) = &*locked(&told) {
                    let _ = tape.ready.try_send(news);
                }
            };
            LiveMix::new(
                Arc::new(open),
                Some(Arc::new(move || Ok(Box::new(device())))),
                Arc::new(tell),
            )
        })
    }

    fn is_current(&self, turn: u64) -> bool {
        self.turn.load(Ordering::Acquire) == turn
    }

    fn open(&self, sound: &str) -> Result<(Arc<MediaFile>, f64), String> {
        let file = match Path::new(sound).is_absolute() {
            true => PathBuf::from(sound),
            false => self.sounds.sound(sound)?,
        };
        let address = MediaAddress::File(file);
        let file = MediaFile::open(&address, &self.tools).map_err(|_| UNREADABLE)?;
        let seconds = file.probe().duration_seconds;
        let seconds = seconds.filter(|seconds| *seconds > 0.0).ok_or(UNREADABLE)?;
        Ok((file, seconds))
    }

    /// Lasts as long as the sound is heard.
    fn play(&self, turn: u64, sound: &str, tell: &TellHearing) -> Result<(), String> {
        let (file, seconds) = self.open(sound)?;
        let timeline = timeline_of(&format!("sound-{turn}"), seconds).ok_or(UNREADABLE)?;
        let (ready, is_ready) = bounded(1);
        {
            let mut tape = locked(&self.tape);
            if !self.is_current(turn) {
                return Ok(());
            }
            *tape = Some(Tape { file, ready });
            self.mix().show(timeline, Arc::default());
            self.mix().cue(0);
        }
        let news = is_ready.recv_timeout(READY_WITHIN);
        news.map_err(|_| UNREADABLE)??;
        if !self.when_current(turn, LiveMix::roll) {
            return Ok(());
        }
        tell(Hearing::Plays { seconds });
        while self.is_current(turn) {
            if self.heard().is_some_and(|heard| heard >= seconds) {
                if self.when_current(turn, LiveMix::pause) {
                    tell(Hearing::Ended);
                }
                return Ok(());
            }
            thread::sleep(TICK);
        }
        Ok(())
    }

    fn when_current(&self, turn: u64, order: impl Fn(&LiveMix)) -> bool {
        let _tape = locked(&self.tape);
        let is_current = self.is_current(turn);
        if is_current {
            order(self.mix());
        }
        is_current
    }

    fn heard(&self) -> Option<f64> {
        let heard = self.mix.get()?.clock().heard(HostTime::now())?;
        Some(heard.sample.max(0.0) / f64::from(RATE))
    }

    fn next_turn(&self) -> u64 {
        let mut tape = locked(&self.tape);
        *tape = None;
        if let Some(mix) = self.mix.get() {
            mix.pause();
        }
        self.turn.fetch_add(1, Ordering::AcqRel) + 1
    }
}

impl Speaker {
    pub fn new(sounds: Arc<dyn Material>, tools: Tools, is_muted: bool) -> Self {
        Self(Arc::new(Shared {
            sounds,
            tools,
            is_muted,
            mix: OnceLock::new(),
            tape: Arc::default(),
            turn: AtomicU64::new(0),
        }))
    }
}

impl Ear for Speaker {
    fn hear(&self, sound: &str, tell: TellHearing) {
        let turn = self.0.next_turn();
        let (shared, sound) = (Arc::clone(&self.0), sound.to_string());
        let played = move || {
            if let Err(why) = shared.play(turn, &sound, &tell)
                && shared.is_current(turn)
            {
                tell(Hearing::Failed(why));
            }
        };
        let started = thread::Builder::new()
            .name("uncut-ear".into())
            .spawn(played);
        if let Err(error) = started {
            tracing::error!("a sound can't be played: {error}");
        }
    }

    fn hush(&self) {
        self.0.next_turn();
    }

    fn heard(&self) -> Option<f64> {
        self.0.heard()
    }

    fn outline(&self, sound: &str, slices: usize) -> Option<Vec<f32>> {
        let (file, seconds) = self.0.open(sound).ok()?;
        let mut source = file.sound().ok()??;
        let peaks = peaks(&mut *source, slices as f64 / seconds, &Cancel::default()).ok()?;
        let loudest = f32::from(peaks.values.iter().copied().max()?.max(1));
        let values = peaks.values.iter().take(slices);
        Some(values.map(|value| f32::from(*value) / loudest).collect())
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.0.next_turn();
    }
}
