//! What the Media section finds beyond the names of the project's own media: moments in the footage,
//! and the media of other projects.

mod links;

use std::sync::Arc;
use std::time::Duration;

use gpui::{Context, Entity, SharedString, Task, Window};
use tokio::sync::mpsc;
use uncut_core::plan::MediaPart;
use uncut_model::{Media, MediaKind};
use uncut_protocol::{
    Client, FootageCancel, FootageFind, FootageFound, FootageHit, FootageSearch, FootageStart,
    FootageStatus, FootageStatusNow, MediaRecent, MediaRecentImport, Nothing, RecentMedia,
    RecentMediaFound, RecentMediaSearch, Refusal, Subscription, WhichRecentMedia, call, subscribe,
};

pub use self::links::{Links, title_of};
use crate::parts::{Popups, Toast};
use crate::session::{Session, Switched};

const TYPING: Duration = Duration::from_millis(150);
/// A moment on the timeline keeps this much on each side of the words.
const ROOM_AROUND: f64 = 0.5;

/// What is looked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Question {
    pub words: String,
    pub is_everywhere: bool,
}

#[derive(Default)]
struct Answers {
    moments: Vec<FootageHit>,
    recent: Vec<RecentMedia>,
}

pub struct Finder {
    client: Arc<dyn Client>,
    session: Entity<Session>,
    question: Question,
    pub moments: Vec<FootageHit>,
    pub recent: Vec<RecentMedia>,
    pub status: Option<FootageStatus>,
    pub problem: Option<SharedString>,
    /// What is brought into the project now.
    pub adding: Option<String>,
    /// How many media the project had when the answers came.
    media_count: usize,
    asking: Option<Task<()>>,
    /// Counts up with the answers.
    pub version: u64,
    _updates: Subscription,
}

impl Finder {
    pub fn new(session: &Entity<Session>, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<FootageStatusNow>(&client, Nothing {}, move |status| {
            send.send(status).ok();
        });
        cx.spawn(async move |this, cx| {
            while let Some(Ok(status)) = receive.recv().await {
                let taken = this.update(cx, |this, cx| this.take_status(status, cx));
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.subscribe(session, |this, _, _: &Switched, cx| this.forget(cx))
            .detach();
        cx.observe(session, |this, _, cx| this.follow_the_media(cx))
            .detach();
        Self {
            client,
            session: session.clone(),
            question: Question::default(),
            moments: Vec::new(),
            recent: Vec::new(),
            status: None,
            problem: None,
            adding: None,
            media_count: 0,
            asking: None,
            version: 0,
            _updates: updates,
        }
    }

    fn take_status(&mut self, status: FootageStatus, cx: &mut Context<Self>) {
        let before = self.status.as_ref().map(|status| status.revision);
        let finds_more = before.is_some_and(|before| before != status.revision);
        self.status = Some(status);
        if finds_more {
            self.ask_again(cx);
        }
        cx.notify();
    }

    fn forget(&mut self, cx: &mut Context<Self>) {
        self.question = Question::default();
        self.adding = None;
        self.asking = None;
        self.answered(Answers::default(), cx);
    }

    /// A media that came into the project is no longer one of another project.
    fn follow_the_media(&mut self, cx: &mut Context<Self>) {
        if self.count_media(cx) != self.media_count {
            self.ask_again(cx);
        }
    }

    fn count_media(&self, cx: &gpui::App) -> usize {
        let board = self.session.read(cx).kept_board();
        board.map_or(0, |board| board.project.media.len())
    }

    pub fn question(&self) -> &Question {
        &self.question
    }

    pub fn is_busy(&self) -> bool {
        self.asking.is_some()
    }

    pub fn ask(&mut self, question: Question, cx: &mut Context<Self>) {
        if self.question == question {
            return;
        }
        let waits = self.question.words != question.words && !question.words.is_empty();
        self.question = question;
        self.send(waits, cx);
    }

    fn ask_again(&mut self, cx: &mut Context<Self>) {
        self.send(false, cx);
    }

    /// An answer to an older question never comes: its task is dropped here.
    fn send(&mut self, waits: bool, cx: &mut Context<Self>) {
        self.media_count = self.count_media(cx);
        let (client, question) = (self.client.clone(), self.question.clone());
        if question == Question::default() {
            self.asking = None;
            self.answered(Answers::default(), cx);
            return;
        }
        self.asking = Some(cx.spawn(async move |this, cx| {
            if waits {
                cx.background_executor().timer(TYPING).await;
            }
            let answers = look_up(&client, question).await;
            this.update(cx, |this, cx| {
                this.asking = None;
                match answers {
                    Ok(answers) => this.answered(answers, cx),
                    Err(refusal) => {
                        this.problem = Some(refusal.message.into());
                        cx.notify();
                    }
                }
            })
            .ok();
        }));
        cx.notify();
    }

    fn answered(&mut self, answers: Answers, cx: &mut Context<Self>) {
        self.moments = answers.moments;
        self.recent = answers.recent;
        self.problem = None;
        self.version += 1;
        cx.notify();
    }

    /// Listens to the project's clips, and to new ones as they come.
    pub fn index(&self, window: &Window, cx: &mut Context<Self>) {
        self.tell::<FootageStart>(window, cx);
    }

    pub fn stop_indexing(&self, window: &Window, cx: &mut Context<Self>) {
        self.tell::<FootageCancel>(window, cx);
    }

    fn tell<M>(&self, window: &Window, cx: &mut Context<Self>)
    where
        M: uncut_protocol::Method<Input = Nothing, Output = ()>,
    {
        let answer = call::<M>(&self.client, Nothing {});
        cx.spawn_in(window, async move |this, cx| {
            if let Err(refusal) = answer.await {
                this.update_in(cx, |_, window, cx| {
                    Popups::toast(Toast::error(refusal.message), window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    /// Brings a media of another project into this one.
    pub fn add(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        if self.adding.is_some() {
            return;
        }
        self.adding = Some(id.to_string());
        let answer = call::<MediaRecentImport>(&self.client, WhichRecentMedia { id: id.into() });
        let open = self.session.read(cx).open();
        let project = open.map_or(String::new(), |open| open.snapshot.dir.clone());
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                this.adding = None;
                let toast = match answer {
                    Ok(added) if added.copied => {
                        Toast::new(format!("{} was copied into this project", added.name))
                    }
                    Ok(added) => Toast::new(format!("{} is in this project", added.name)),
                    Err(refusal) => Toast::error(refusal.message),
                };
                Popups::toast(toast.of(project), window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.is_busy() || self.adding.is_some()
    }
}

async fn look_up(client: &Arc<dyn Client>, question: Question) -> Result<Answers, Refusal> {
    let Question {
        words,
        is_everywhere,
    } = question;
    let moments = match words.is_empty() {
        true => FootageFound { hits: Vec::new() },
        false => {
            let search = FootageSearch {
                query: words.clone(),
                this_project: !is_everywhere,
                limit: None,
            };
            call::<FootageFind>(client, search).await?
        }
    };
    let recent = match is_everywhere {
        false => RecentMediaFound {
            entries: Vec::new(),
        },
        true => {
            let search = RecentMediaSearch {
                query: Some(words).filter(|words| !words.is_empty()),
                ..RecentMediaSearch::default()
            };
            call::<MediaRecent>(client, search).await?
        }
    };
    Ok(Answers {
        moments: moments.hits,
        recent: recent.entries,
    })
}

/// The stretch of its file that a moment puts on the timeline. A photo has none.
pub fn stretch_of(moment: &FootageHit, media: &Media, fps: f64) -> Option<MediaPart> {
    if media.kind == MediaKind::Image {
        return None;
    }
    let from = ((moment.start - ROOM_AROUND) * fps).floor().max(0.0);
    let to = ((moment.end + ROOM_AROUND) * fps).ceil();
    let whole = media.probe.as_ref().and_then(|probe| probe.frames);
    let to = whole.map_or(to, |whole| to.min(whole));
    let from = from.min(to - 1.0).max(0.0);
    let frames = (to - from).max(1.0);
    Some(MediaPart { from, frames })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uncut_model::JsonField as _;
    use uncut_protocol::{FootageKind, FootageSource, MediaOfProject};

    fn moment(start: f64, end: f64) -> FootageHit {
        FootageHit {
            id: "m".into(),
            fingerprint: "f".into(),
            source: FootageSource::Speech,
            start,
            end,
            before: String::new(),
            matched: "harbour".into(),
            after: String::new(),
            path: "/clip.mov".into(),
            name: "clip.mov".into(),
            kind: FootageKind::Video,
            project: MediaOfProject {
                dir: "/p".into(),
                name: "P".into(),
            },
            media: Some("clip".into()),
            recent: "r".into(),
        }
    }

    fn media(kind: &str) -> Media {
        let probe = json!({ "frames": 300 });
        let media = json!({ "id": "clip", "kind": kind, "name": "c", "path": "c", "probe": probe });
        Media::from_value(media).unwrap()
    }

    #[test]
    fn a_moment_keeps_room_around_it_inside_its_file() {
        let part = |start, end| {
            let part = stretch_of(&moment(start, end), &media("video"), 30.0).unwrap();
            (part.from, part.frames)
        };
        assert_eq!(part(2.0, 3.0), (45.0, 60.0));
        assert_eq!(part(0.1, 1.0), (0.0, 45.0));
        assert_eq!(part(9.0, 9.9), (255.0, 45.0));
        assert_eq!(part(14.0, 15.0), (299.0, 1.0));
        assert_eq!(stretch_of(&moment(0.0, 0.0), &media("image"), 30.0), None);
    }
}
