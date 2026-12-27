//! One turn of the script: it reads, looks, edits and writes its answer word by word.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use uncut_core::Timeline;
use uncut_model::{InsertItem, Op, Project};
use uncut_ui::agent::{
    Agent, Context, Critic, CriticStatus, EditUndo, Finding, Message, Now, Piece, Queued, Reply,
    Request, RequestKind, Round, Status, Step, StepStatus, Still, Turn, TurnEdit, TurnStatus,
};

use super::{Actors, Scene, in_words};

const BEAT: Duration = Duration::from_millis(350);
const WORD: Duration = Duration::from_millis(35);
const TITLE: f64 = 60.0;

pub fn step(done: &str, seconds: f64, input: &str, result: &str) -> Step {
    Step {
        done: done.to_string(),
        status: StepStatus::Done,
        seconds: Some(seconds),
        input: input.to_string(),
        result: result.to_string(),
        is_thinking: false,
        frames: Vec::new(),
        steps: Vec::new(),
    }
}

/// A shot without a title and room for one over it.
fn untitled(project: &Arc<Project>) -> Option<(String, f64, String, f64)> {
    let timeline = Timeline::new(project);
    let main = project.tracks.iter().position(|track| track.is_main())?;
    let titles = project.tracks.iter().find(|track| track.id == "titles")?;
    let taken = |from: f64, to: f64| {
        titles.items.iter().any(|item| {
            let start = item.start.unwrap_or(0.0);
            start < to && start + item.duration > from
        })
    };
    let shots = project.tracks[main].items.iter();
    let mut shots = shots.zip(timeline.layout().starts(main));
    shots.find_map(|(shot, start)| {
        let at = start + 24.0;
        if shot.duration < TITLE + 24.0 || taken(at, at + TITLE) {
            return None;
        }
        let id = shot.media.clone()?;
        let media = project.media.iter().find(|media| media.id == id)?;
        Some((media.name.clone(), at, id, shot.in_frame.unwrap_or(0.0)))
    })
}

fn clock(frame: f64, fps: f64) -> String {
    let seconds = (frame / fps) as u64;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

struct Part<'a> {
    actors: &'a Actors,
    agent: String,
    turn: String,
    number: u64,
}

impl Part<'_> {
    fn goes_on(&self) -> bool {
        self.actors.with(|stage| stage.playing == self.number)
    }

    /// False when somebody stopped it meanwhile.
    fn pause(&self, time: Duration) -> bool {
        std::thread::sleep(time);
        self.goes_on()
    }

    fn now(&self, doing: &str) {
        self.actors.change_agent(&self.agent, |agent| {
            agent.now = Some(Now {
                doing: doing.to_string(),
                since: Instant::now(),
            });
        });
    }

    fn did(&self, step: Step) {
        self.actors
            .change_turn(&self.turn, |turn| turn.pieces.push(Piece::Step(step)));
    }

    fn say(&self, text: &str) -> bool {
        self.actors.change_turn(&self.turn, |turn| {
            turn.pieces.push(Piece::Text {
                text: String::new(),
                live: true,
            });
        });
        for word in text.split_inclusive(' ') {
            if !self.pause(WORD) {
                return false;
            }
            self.actors.change_turn(&self.turn, |turn| {
                if let Some(Piece::Text { text, .. }) = turn.pieces.last_mut() {
                    text.push_str(word);
                }
            });
        }
        self.actors.change_turn(&self.turn, |turn| {
            if let Some(Piece::Text { live, .. }) = turn.pieces.last_mut() {
                *live = false;
            }
        });
        true
    }

    fn play(&self) -> Option<()> {
        self.now("Reading the timeline");
        self.pause(BEAT).then_some(())?;
        let project = self.actors.memory.project()?;
        let fps = project.canvas.fps;
        let items: usize = project.tracks.iter().map(|track| track.items.len()).sum();
        self.did(step(
            "Read the timeline",
            1.0,
            "project_read",
            &format!("{items} items on {} tracks", project.tracks.len()),
        ));
        let Some((name, at, media, from)) = untitled(&project) else {
            self.say("Every shot already has its title, so I left the film as it is.");
            return None;
        };
        self.now(&format!("Looking at {name}"));
        self.pause(BEAT).then_some(())?;
        let mut look = step(
            &format!("Looked at 3 frames of {name}"),
            2.0,
            &format!("media_look {media}"),
            "Calm water on the left, a clear lower third.",
        );
        look.frames = [0.0, 40.0, 80.0]
            .map(|frame| (media.clone(), (from + frame) / fps))
            .into();
        self.did(look);
        self.now(&format!("Placing “{name}” at {}", clock(at, fps)));
        self.pause(BEAT).then_some(())?;
        let id = format!("title-by-{}", self.turn);
        let item = json!({
            "id": id, "type": "text", "text": name, "start": at, "duration": TITLE,
        });
        let item = item.as_object().cloned().unwrap_or_default();
        let op: Op = InsertItem::new("titles".to_string(), item).into();
        let edit = TurnEdit {
            id: format!("{}-1", self.turn),
            line: format!("Added the title “{name}”"),
            frame: Some(at),
            item: Some(id),
            is_undone: false,
            undo: EditUndo::Alone,
        };
        self.actors.edit(&self.turn, &[op], edit).then_some(())?;
        self.did(step("Added a title", 1.0, "project_edit", "Added 1 item"));
        let time = clock(at, fps);
        self.say(&format!(
            "The title “{name}” now sits at {time}, in the same style as the others. It leaves \
             before the next cut, so nothing overlaps."
        ))
        .then_some(())?;
        self.actors.change_turn(&self.turn, |turn| {
            turn.pieces.push(Piece::Critic(passed()));
        });
        Some(())
    }

    fn finish(&self) {
        if !self.goes_on() {
            return;
        }
        let queued = self.actors.with(|stage| {
            let agents = &mut stage.state.agents;
            let agent = agents.iter_mut().find(|it| it.id == self.agent)?;
            agent.status = Status::Idle;
            agent.now = None;
            agent.context = Some(grown(agent.context));
            agent.queued.take()
        });
        self.actors.change_turn(&self.turn, |turn| {
            turn.status = TurnStatus::Done;
            turn.seconds = turn.pieces.iter().map(seconds_of).sum::<f64>().max(1.0);
        });
        if let Some(queued) = queued {
            let message = Message {
                text: queued.text,
                ..Message::default()
            };
            self.actors.receive(&self.agent, message);
        }
    }
}

fn seconds_of(piece: &Piece) -> f64 {
    match piece {
        Piece::Step(step) => step.seconds.unwrap_or_default(),
        _ => 1.0,
    }
}

fn grown(context: Option<Context>) -> Context {
    match context {
        Some(context) => Context {
            talk: context.talk + 9_000.0,
            ..context
        },
        None => Context {
            window: 200_000.0,
            tools: 38_000.0,
            talk: 9_000.0,
            message: 2_000.0,
            shortened_at: None,
        },
    }
}

pub fn passed() -> Critic {
    let scores = [
        ("Hook", 8.0),
        ("Readability", 9.0),
        ("Motion", 8.0),
        ("Variety", 7.0),
        ("Sound", 8.0),
    ];
    Critic {
        status: CriticStatus::Passed,
        line: None,
        rounds: vec![Round {
            number: 1,
            part: None,
            fixes: Vec::new(),
            scores: scores.map(|(name, score)| (name.to_string(), score)).into(),
            findings: vec![Finding {
                id: "finding-1".to_string(),
                text: "The last shot could hold half a second longer.".to_string(),
                seconds: Some(20.0),
                picture: Some(Still::Shot("blue-hour".to_string(), 5.0)),
                is_required: false,
                is_intended: false,
                is_back: false,
            }],
        }],
    }
}

impl Actors {
    pub(super) fn receive(&self, agent: &str, message: Message) {
        let is_busy = self.with(|stage| {
            let mut agents = stage.state.agents.iter();
            agents.any(|it| it.id == agent && it.status != Status::Idle)
        });
        if is_busy {
            self.change_agent(agent, |agent| {
                let text = match agent.queued.take() {
                    Some(before) => format!("{}\n\n{}", before.text, message.text),
                    None => message.text,
                };
                agent.queued = Some(Queued {
                    text,
                    ..Queued::default()
                });
            });
            return;
        }
        let part = self.begin(agent, message);
        let actors = self.clone();
        std::thread::spawn(move || {
            let part = Part {
                actors: &actors,
                agent: part.0,
                turn: part.1,
                number: part.2,
            };
            match actors.opening(&part.agent, &part.turn) {
                true => {}
                false => {
                    part.play();
                    part.finish();
                }
            }
        });
    }

    fn begin(&self, id: &str, message: Message) -> (String, String, u64) {
        let revision = self.memory.revision();
        let mut begun = (id.to_string(), String::new(), 0);
        self.change(|stage| {
            stage.playing += 1;
            stage.count += 1;
            let turn = format!("turn-{}", stage.count);
            begun.1.clone_from(&turn);
            begun.2 = stage.playing;
            let by_user = stage
                .marks
                .last()
                .map_or(0, |mark| revision.saturating_sub(mark.revision));
            let model = stage.state.models.iter().find(|it| it.id == message.model);
            let model = model.or(stage.state.models.first());
            let model = model.map(|it| it.name.clone()).unwrap_or_default();
            let Some(agent) = stage.state.agents.iter_mut().find(|it| it.id == id) else {
                return;
            };
            agent.status = Status::Working;
            agent.trouble = None;
            if let Some(newest) = agent.newest_chat() {
                agent.chat = newest.id.clone();
            }
            name_chat(agent, &message.text);
            stage.state.turns.push(Arc::new(Turn {
                id: turn,
                agent: agent.id.clone(),
                chat: agent.chat.clone(),
                prompt: message.text,
                chips: message.chips,
                by_user: vec!["Trimmed a shot".to_string(); by_user as usize],
                status: TurnStatus::Running,
                pieces: Vec::new(),
                change: None,
                model,
                seconds: 0.0,
                spend: 0.0,
            }));
        });
        begun
    }

    /// In some scenes the turn first asks something. It goes on with the answer.
    fn opening(&self, agent: &str, turn: &str) -> bool {
        let scene = self.with(|stage| std::mem::take(&mut stage.scene));
        let Some(request) = scene.request(turn) else {
            return false;
        };
        self.ask(agent, request);
        true
    }

    pub(super) fn ask(&self, agent: &str, request: Request) {
        self.change_agent(agent, |agent| {
            agent.status = Status::Waiting;
            agent.requests.push(Arc::new(request));
        });
    }

    pub(super) fn take_reply(&self, id: &str, reply: &Reply) {
        let found = self.with(|stage| {
            let agents = &mut stage.state.agents;
            let agent = agents
                .iter_mut()
                .find(|agent| agent.requests.iter().any(|it| it.id == id))?;
            let request = agent.requests.iter().find(|it| it.id == id)?.clone();
            agent.requests.retain(|it| it.id != id);
            if agent.requests.is_empty() {
                agent.status = Status::Working;
            }
            Some((agent.id.clone(), agent.requests.is_empty(), request))
        });
        let Some((agent, is_last, request)) = found else {
            return;
        };
        let turn = self.with(|stage| {
            let turns = stage.state.turns.iter().rev();
            let mut running = turns.filter(|it| it.status == TurnStatus::Running);
            running.find(|it| it.agent == agent).map(|it| it.id.clone())
        });
        let Some(turn) = turn else { return };
        self.change_turn(&turn, |turn| turn.pieces.push(outcome(&request, reply)));
        if matches!(request.kind, RequestKind::Storyboard) && is_approval(reply) {
            self.change(|stage| {
                if let Some(plan) = &mut stage.state.plan {
                    Arc::make_mut(plan).is_approved = true;
                }
            });
        }
        if !is_last {
            return;
        }
        let actors = self.clone();
        let number = self.with(|stage| stage.playing);
        let is_refused =
            matches!(request.kind, RequestKind::Permission { .. }) && *reply == Reply::No;
        std::thread::spawn(move || {
            let part = Part {
                actors: &actors,
                agent,
                turn,
                number,
            };
            match is_refused {
                true => drop(part.say("I leave the music out then. Nothing changed.")),
                false => drop(part.play()),
            }
            part.finish();
        });
    }

    pub(super) fn send_queued(&self, id: &str) {
        let text = self.with(|stage| {
            let agents = &mut stage.state.agents;
            let agent = agents.iter_mut().find(|it| it.id == id)?;
            agent.queued.take()
        });
        if let Some(queued) = text {
            self.stop(id);
            let message = Message {
                text: queued.text,
                ..Message::default()
            };
            self.receive(id, message);
        }
    }
}

fn is_approval(reply: &Reply) -> bool {
    matches!(reply, Reply::Storyboard { is_approved, .. } if *is_approved)
}

fn outcome(request: &Request, reply: &Reply) -> Piece {
    match &request.kind {
        RequestKind::Question { options, .. } => Piece::Answered {
            question: request.text.clone(),
            answer: in_words(reply, options),
        },
        RequestKind::Storyboard => Piece::Answered {
            question: request.text.clone(),
            answer: match reply {
                _ if is_approval(reply) => "Approved".to_string(),
                Reply::Storyboard {
                    note: Some(note), ..
                } => note.clone(),
                _ => "Not yet".to_string(),
            },
        },
        _ => {
            let is_yes = matches!(reply, Reply::Yes | Reply::Always);
            let mut step = step(
                match is_yes {
                    true => "Downloaded the music you allowed",
                    false => "Went on without the download",
                },
                2.0,
                "",
                match is_yes {
                    true => "",
                    false => "You said no, so nothing was fetched.",
                },
            );
            if let RequestKind::Permission { target, .. } = &request.kind {
                step.input.clone_from(target);
            }
            Piece::Step(step)
        }
    }
}

fn name_chat(agent: &mut Agent, text: &str) {
    let chat = agent.chats.iter_mut().find(|chat| chat.id == agent.chat);
    if let Some(chat) = chat.filter(|chat| chat.title == "New chat") {
        chat.title = text.chars().take(36).collect();
        chat.when = "Today".to_string();
    }
}

impl Scene {
    /// What the first turn of a scene asks for.
    fn request(self, turn: &str) -> Option<Request> {
        let kind = match self {
            Self::Permission => super::scenes::permission(),
            Self::Question => super::scenes::question(),
            _ => return None,
        };
        Some(super::scenes::request(&format!("{turn}-ask"), kind))
    }
}
