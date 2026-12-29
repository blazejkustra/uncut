//! The voices of the offline voiceover, and the clone of one that is made now.

use gpui::{Context, Entity, EventEmitter, SharedString, Window};
use tokio::sync::mpsc;
use uncut_protocol::{
    CloneVoice, Nothing, Subscription, VoiceInfo, VoiceJob, VoicePhase, VoicesCancel, VoicesClone,
    VoicesRemove, VoicesState, VoicesStateNow, WhichVoice, call, subscribe,
};

use crate::session::Session;

pub struct Voices {
    session: Entity<Session>,
    state: VoicesState,
    /// The last clone that began in this window.
    started: Option<String>,
    refused: Option<SharedString>,
    _updates: Subscription,
}

pub enum News {
    /// The list isn't the same any more.
    Changed,
    /// The clone of this window became this voice.
    Cloned(String),
}

impl EventEmitter<News> for Voices {}

impl Voices {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<VoicesStateNow>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(Ok(state)) = receive.recv().await {
                if this.update(cx, |this, cx| this.take(state, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            session: session.clone(),
            state: VoicesState::default(),
            started: None,
            refused: None,
            _updates: updates,
        }
    }

    fn take(&mut self, state: VoicesState, cx: &mut Context<Self>) {
        if self.state == state {
            return;
        }
        let is_same_list = self.state.voices == state.voices;
        self.state = state;
        if !is_same_list {
            cx.emit(News::Changed);
        }
        self.tell_the_end(cx);
        cx.notify();
    }

    fn tell_the_end(&mut self, cx: &mut Context<Self>) {
        let done = self.own_job().filter(|job| job.phase == VoicePhase::Done);
        if let Some(voice) = done.and_then(|job| job.voice.clone()) {
            self.started = None;
            cx.emit(News::Cloned(voice.id));
        }
    }

    fn own_job(&self) -> Option<&VoiceJob> {
        let job = self.state.clone.as_ref();
        job.filter(|job| self.started.as_ref() == Some(&job.id))
    }

    /// The clone that runs, also one of an agent.
    pub fn running(&self) -> Option<&VoiceJob> {
        let job = self.state.clone.as_ref();
        job.filter(|job| job.phase == VoicePhase::Running)
    }

    pub fn problem(&self) -> Option<SharedString> {
        let failed = || self.own_job()?.error.clone().map(Into::into);
        self.refused.clone().or_else(failed)
    }

    /// One of the user's, by its id.
    pub fn cloned(&self, id: &str) -> Option<&VoiceInfo> {
        let mut voices = self.state.voices.iter();
        voices.find(|voice| !voice.preset && voice.id == id)
    }

    pub fn clone_voice(&mut self, asked: CloneVoice, cx: &mut Context<Self>) {
        (self.refused, self.started) = (None, None);
        let asked = call::<VoicesClone>(&self.session.read(cx).client, asked);
        cx.spawn(async move |this, cx| {
            let answer = asked.await;
            this.update(cx, |this, cx| {
                match answer {
                    Ok(started) => this.started = Some(started.job_id),
                    Err(refusal) => this.refused = Some(refusal.message.into()),
                }
                this.tell_the_end(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn cancel(&self, cx: &Context<Self>) {
        let asked = call::<VoicesCancel>(&self.session.read(cx).client, Nothing {});
        cx.background_executor().spawn(asked).detach();
    }

    pub fn remove(&mut self, id: String, cx: &mut Context<Self>) {
        self.refused = None;
        let asked = call::<VoicesRemove>(&self.session.read(cx).client, WhichVoice { id });
        cx.spawn(async move |this, cx| {
            if let Err(refusal) = asked.await {
                this.update(cx, |this, cx| {
                    this.refused = Some(refusal.message.into());
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }
}
