//! The one sound of the library that is heard, alone or together with the timeline.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{AppContext as _, Context, Entity, SharedString, Task};
use tokio::sync::mpsc;

use crate::host::{Ear, Hearing};
use crate::transport::Transport;

/// How many slices of a sound are drawn.
pub const SLICES: usize = 48;
/// How often the part that was heard is drawn again.
const TICK: Duration = Duration::from_millis(50);

pub type Outline = Arc<Vec<f32>>;

pub struct Listening {
    ear: Arc<dyn Ear>,
    transport: Entity<Transport>,
    now: Option<Now>,
    /// The sound that couldn't be heard, and why.
    failed: Option<(String, SharedString)>,
    /// None for one that is worked out, or can't be.
    outlines: HashMap<String, Option<Outline>>,
}

struct Now {
    sound: String,
    is_together: bool,
    /// None until it is heard.
    seconds: Option<f64>,
    /// Where the timeline began to play with it.
    from: Option<f64>,
    _news: Task<()>,
    _ticks: Option<Task<()>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    Loading,
    /// The part of it that was heard, 0 to 1.
    Part(f32),
}

impl Listening {
    pub fn new(ear: Arc<dyn Ear>, transport: Entity<Transport>, cx: &mut Context<Self>) -> Self {
        cx.observe(&transport, |this, transport, cx| {
            let has_begun = this.now.as_ref().is_some_and(|now| now.from.is_some());
            if has_begun && transport.read(cx).position().rate == 0.0 {
                this.stop(cx);
            }
        })
        .detach();
        Self {
            ear,
            transport,
            now: None,
            failed: None,
            outlines: HashMap::new(),
        }
    }

    pub fn sound(&self) -> Option<&str> {
        self.now.as_ref().map(|now| now.sound.as_str())
    }

    pub fn heard(&self, sound: &str) -> Option<Heard> {
        let now = self.now.as_ref().filter(|now| now.sound == sound)?;
        let Some(seconds) = now.seconds else {
            return Some(Heard::Loading);
        };
        let heard = self.ear.heard().unwrap_or(0.0);
        Some(Heard::Part((heard / seconds).clamp(0.0, 1.0) as f32))
    }

    /// Whether this one is heard, together with the timeline or without it.
    pub fn is_on(&self, sound: &str, is_together: bool) -> bool {
        let now = self.now.as_ref();
        now.is_some_and(|now| now.sound == sound && now.is_together == is_together)
    }

    pub fn problem(&self, sound: &str) -> Option<&SharedString> {
        let failed = self.failed.as_ref();
        failed.filter(|(id, _)| id == sound).map(|(_, why)| why)
    }

    pub fn outline(&self, sound: &str) -> Option<&Outline> {
        self.outlines.get(sound)?.as_ref()
    }

    /// Plays a sound from its start, or stops it when it is heard that way already.
    pub fn toggle(&mut self, sound: &str, is_together: bool, cx: &mut Context<Self>) {
        let is_on = self.is_on(sound, is_together);
        self.stop(cx);
        if is_on {
            return;
        }
        self.failed = None;
        if is_together {
            self.transport.read(cx).pause();
        }
        let (send, mut receive) = mpsc::unbounded_channel();
        let tell = Box::new(move |news| {
            send.send(news).ok();
        });
        self.ear.hear(sound, tell);
        let news = cx.spawn(async move |this, cx| {
            while let Some(news) = receive.recv().await {
                if this.update(cx, |this, cx| this.take(news, cx)).is_err() {
                    break;
                }
            }
        });
        self.now = Some(Now {
            sound: sound.to_string(),
            is_together,
            seconds: None,
            from: None,
            _news: news,
            _ticks: None,
        });
        cx.notify();
    }

    fn take(&mut self, news: Hearing, cx: &mut Context<Self>) {
        let Some(now) = &mut self.now else {
            return;
        };
        match news {
            Hearing::Plays { seconds } => {
                now.seconds = Some(seconds);
                now._ticks = Some(cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor().timer(TICK).await;
                        if this.update(cx, |_, cx| cx.notify()).is_err() {
                            return;
                        }
                    }
                }));
                if now.is_together {
                    now.from = Some(self.transport.update(cx, |transport, cx| {
                        transport.close_source(cx);
                        transport.player().play(1.0);
                        transport.frame()
                    }));
                }
                let sound = now.sound.clone();
                self.draw_outline(sound, cx);
            }
            Hearing::Ended => self.stop(cx),
            Hearing::Failed(why) => {
                self.failed = Some((now.sound.clone(), why.into()));
                self.stop(cx);
            }
        }
        cx.notify();
    }

    fn draw_outline(&mut self, sound: String, cx: &mut Context<Self>) {
        if self.outlines.contains_key(&sound) {
            return;
        }
        self.outlines.insert(sound.clone(), None);
        let (ear, wanted) = (Arc::clone(&self.ear), sound.clone());
        let drawing = cx.background_spawn(async move { ear.outline(&wanted, SLICES) });
        cx.spawn(async move |this, cx| {
            let outline = drawing.await.map(Arc::new);
            this.update(cx, |this, cx| {
                this.outlines.insert(sound, outline);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Silence. The playhead goes back to where the timeline began to play with the sound.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(now) = self.now.take() else {
            return;
        };
        self.ear.hush();
        if let Some(from) = now.from {
            self.transport.update(cx, |transport, cx| {
                if transport.source().is_none() {
                    transport.pause();
                    transport.seek(from, cx);
                }
            });
        }
        cx.notify();
    }
}
