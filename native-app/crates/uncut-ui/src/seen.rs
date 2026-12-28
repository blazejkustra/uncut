//! What is found in the footage of the open project: people, faces and objects that items follow.

mod line_up;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{AppContext as _, Context, Entity, SharedString, WeakEntity, Window};
use tokio::sync::mpsc;
use uncut_model::{Id, Item, ModuleUse};
use uncut_protocol::{
    Client, DrawnBox, FoundFace, Nothing, ProxyPhase, ProxyState, ProxyStates, ProxyWait,
    PutBehind, Reframe, SplitAtShots, Subscription, TrackObject, TrackedItem, VisionBehind,
    VisionEdited, VisionMode, VisionOutput, VisionPart, VisionPeopleCancel, VisionReframe,
    VisionSplitAtShots, VisionTrack, VisionTrackCancel, call, subscribe,
};

pub use self::line_up::use_sound;
use crate::session::{Session, Switched};

const CUTOUT: &str = "effect.cutout";
pub const FACE_BLUR: &str = "effect.face-blur";

/// What an effect needs to know of the footage.
pub fn looked_for(effect: &ModuleUse) -> Option<(VisionOutput, Option<VisionMode>)> {
    match effect.module.as_str() {
        CUTOUT => {
            let params = effect.params.as_ref();
            let mode = params.and_then(|it| it.get("mode")?.as_str());
            let mode = match mode {
                Some("subject") => VisionMode::Subject,
                _ => VisionMode::Person,
            };
            Some((VisionOutput::Matte, Some(mode)))
        }
        FACE_BLUR => Some((VisionOutput::Faces, None)),
        _ => None,
    }
}

/// An object is about to be drawn a box around.
#[derive(Clone, Debug, PartialEq)]
pub struct Picking {
    /// What will follow it, and the clip it is in.
    pub item: Id,
    pub target: Id,
    pub scales: bool,
}

pub struct SeenThings {
    client: Arc<dyn Client>,
    session: WeakEntity<Session>,
    states: Vec<ProxyState>,
    /// Items whose edit waits for what is looked for.
    waiting: HashSet<Id>,
    /// Recordings that are listened to.
    lining_up: Option<Vec<Id>>,
    /// What was lined up last, until another project is opened.
    in_line: Vec<Id>,
    /// How the last one of an item ended, when there is something to say about it.
    notes: HashMap<Id, SharedString>,
    pub picking: Option<Picking>,
    /// The clip that was chosen for an item to follow something in.
    pub targets: HashMap<Id, Id>,
    /// Items that will also grow and shrink with the object.
    pub scaling: HashSet<Id>,
    _states: Subscription,
}

impl SeenThings {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let states = subscribe::<ProxyStates>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(Ok(states)) = receive.recv().await {
                let took = this.update_in(cx, |this, window, cx| this.take(states, window, cx));
                if took.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.subscribe(session, |this, _, _: &Switched, cx| this.forget(cx))
            .detach();
        Self {
            client,
            session: session.downgrade(),
            states: Vec::new(),
            waiting: HashSet::new(),
            lining_up: None,
            in_line: Vec::new(),
            notes: HashMap::new(),
            picking: None,
            targets: HashMap::new(),
            scaling: HashSet::new(),
            _states: states,
        }
    }

    fn take(&mut self, mut states: Vec<ProxyState>, window: &mut Window, cx: &mut Context<Self>) {
        states.retain(|state| state.vision.is_some());
        if self.states != states {
            self.states = states;
            self.tell_how_far(window, cx);
            cx.notify();
        }
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.notes.clear();
        self.targets.clear();
        self.scaling.clear();
        self.in_line.clear();
        self.picking = None;
        cx.notify();
    }

    fn parts(&self) -> impl Iterator<Item = (&ProxyState, &VisionPart)> {
        let states = self.states.iter();
        states.filter_map(|state| Some((state, state.vision.as_ref()?)))
    }

    fn of(&self, media: &str, output: VisionOutput, mode: Option<VisionMode>) -> Vec<&ProxyState> {
        let of_media = self.parts().filter(|(state, part)| {
            state.media_id == media && part.output == output && part.mode == mode
        });
        of_media.map(|(state, _)| state).collect()
    }

    /// What a clip's effect says while its footage is looked at, or when that didn't work.
    pub fn told(
        &self,
        media: &str,
        output: VisionOutput,
        mode: Option<VisionMode>,
    ) -> Option<Told> {
        let states = self.of(media, output, mode);
        let state = states
            .iter()
            .find(|state| state.phase != ProxyPhase::Done)?;
        Some(Told::of(state, output))
    }

    /// All that the picture of an item still lacks, or why it won't come.
    pub fn told_of(&self, item: &Item) -> Vec<Told> {
        let effects = item.effects.iter().flatten();
        let looks = effects.filter_map(looked_for);
        let told = looks.filter_map(|(output, mode)| self.told(item.media.as_ref()?, output, mode));
        let asked = self
            .asked(&item.id)
            .filter(|_| self.listened_to() != Some(&item.id));
        told.chain(asked).collect()
    }

    /// The faces of a media, once they were looked for.
    pub fn faces(&self, media: &str) -> Option<Vec<FoundFace>> {
        let states = self.of(media, VisionOutput::Faces, None).into_iter();
        let parts = states.filter_map(|state| state.vision.as_ref()?.faces.as_ref());
        let lists: Vec<_> = parts.collect();
        (!lists.is_empty()).then(|| lists.into_iter().flatten().copied().collect())
    }

    /// How far the edit of an item is that waits for something to be found.
    pub fn asked(&self, item: &str) -> Option<Told> {
        if !self.waiting.contains(item) {
            return None;
        }
        let mut parts = self.parts();
        let own = parts.find(|(_, part)| part.item.as_deref() == Some(item));
        Some(own.map_or_else(Told::soon, |(state, part)| Told::of(state, part.output)))
    }

    /// How far looking for the people in all shots of the film is, or why it ended.
    pub fn film(&self) -> Option<Told> {
        let mut parts = self.parts();
        let film = parts.find(|(_, part)| part.output == VisionOutput::Film);
        film.map(|(state, part)| Told::of(state, part.output))
    }

    /// Stops it, or closes what it ended with.
    pub fn cancel_film(&self, cx: &mut Context<Self>) {
        let answer = call::<VisionPeopleCancel>(&self.client, Nothing {});
        cx.background_spawn(async move { answer.await.ok() })
            .detach();
    }

    pub fn note(&self, item: &str) -> Option<SharedString> {
        self.notes.get(item).cloned()
    }

    pub fn pick(&mut self, picking: Option<Picking>, cx: &mut Context<Self>) {
        if self.picking != picking {
            self.picking = picking;
            cx.notify();
        }
    }

    pub fn reframe(&mut self, item: &str, cx: &mut Context<Self>) {
        let asked = Reframe {
            item_id: item.to_owned(),
            zoom: None,
        };
        let answer = call::<VisionReframe>(&self.client, asked);
        self.wait_for(item, answer, cx);
    }

    /// Nothing changes when nobody is in the clip under the texts.
    pub fn put_behind(&mut self, texts: Vec<Id>, cx: &mut Context<Self>) {
        let Some(first) = texts.first().cloned() else {
            return;
        };
        let answer = call::<VisionBehind>(&self.client, PutBehind { item_ids: texts });
        self.wait_for(&first, answer, cx);
    }

    /// The first clip shows how far it is.
    pub fn split_at_shots(&mut self, clips: Vec<Id>, window: &Window, cx: &mut Context<Self>) {
        let Some(first) = clips.first().cloned() else {
            return;
        };
        let asked = SplitAtShots { item_ids: clips };
        let answer = call::<VisionSplitAtShots>(&self.client, asked);
        let session = self.session.clone();
        self.waiting.insert(first.clone());
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.waiting.remove(&first);
                cx.notify();
            })
            .ok();
            if let Err(refusal) = answer {
                let say = |_: &mut Session, window: &mut Window, cx: &mut Context<Session>| {
                    Session::say(refusal.message, window, cx);
                };
                session.update_in(cx, say).ok();
            }
        })
        .detach();
    }

    /// Follows what is in the box from this frame on. The box is in pixels of the canvas.
    pub fn track(&mut self, picking: Picking, frame: f64, area: DrawnBox, cx: &mut Context<Self>) {
        let asked = TrackObject {
            item_id: picking.item.clone(),
            target_id: picking.target,
            frame,
            area,
            scale: picking.scales.then_some(true),
        };
        let answer = call::<VisionTrack>(&self.client, asked);
        self.wait_for(&picking.item, answer, cx);
    }

    fn wait_for(
        &mut self,
        item: &str,
        answer: uncut_protocol::Answer<VisionEdited>,
        cx: &mut Context<Self>,
    ) {
        let item = item.to_owned();
        self.waiting.insert(item.clone());
        self.notes.remove(&item);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.waiting.remove(&item);
                let note = match answer {
                    Ok(edited) => edited.note,
                    Err(refusal) => Some(refusal.message),
                };
                if let Some(note) = note {
                    this.notes.insert(item, note.into());
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn cancel(&self, item: &str, cx: &mut Context<Self>) {
        let asked = TrackedItem {
            item_id: item.to_owned(),
        };
        let answer = call::<VisionTrackCancel>(&self.client, asked);
        cx.background_spawn(async move { answer.await.ok() })
            .detach();
    }
}

/// A line about work on footage.
#[derive(Clone, Debug, PartialEq)]
pub struct Told {
    pub text: SharedString,
    /// 0 to 1, while it runs.
    pub part: Option<f64>,
    pub has_failed: bool,
}

impl Told {
    fn soon() -> Self {
        Self {
            text: "Looking at the clip…".into(),
            part: None,
            has_failed: false,
        }
    }

    fn of(state: &ProxyState, output: VisionOutput) -> Self {
        let work = match output {
            VisionOutput::Matte => "Removing the background",
            VisionOutput::Faces => "Finding faces",
            VisionOutput::Track => "Following the object",
            VisionOutput::Lead => "Finding who to follow",
            VisionOutput::People => "Looking for a person",
            VisionOutput::Film => "Finding the people in the shots",
            VisionOutput::Shots => "Finding the shot changes",
            VisionOutput::Sounds => "Listening to the recordings",
        };
        let part = state.progress.unwrap_or_default();
        let text = match (state.phase, state.waiting) {
            (ProxyPhase::Failed, _) => {
                let why = state.error.clone();
                why.unwrap_or_else(|| format!("{work} didn't work."))
            }
            (_, Some(ProxyWait::Export)) => format!("{work} waits for the export to finish"),
            (ProxyPhase::Queued, None) => format!("{work} waits for its turn"),
            _ => format!("{work}… {} %", (part * 100.0).round()),
        };
        Self {
            text: text.into(),
            part: (state.phase == ProxyPhase::Running).then_some(part),
            has_failed: state.phase == ProxyPhase::Failed,
        }
    }
}
