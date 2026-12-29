//! Conversations to start with.

use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_ui::agent::{
    Beat, Chip, ChipKind, Context, Critic, CriticStatus, EditUndo, Fact, Finding, Fix, Help, Note,
    Now, Offer, Piece, Plan, ProjectChange, Queued, Request, RequestKind, Round, Status, Still,
    Topic, Trouble, Turn, TurnEdit, TurnStatus, UndoState,
};

use super::acting::{passed, step};
use super::{Actors, Mark, fresh_chat};

/// What the chat holds at the start. `Permission` and `Question` ask in their first turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scene {
    #[default]
    Fresh,
    Talk,
    Permission,
    Question,
    Storyboard,
    Critic,
    Limit,
    Long,
}

impl Scene {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "fresh" => Self::Fresh,
            "talk" => Self::Talk,
            "permission" => Self::Permission,
            "question" => Self::Question,
            "storyboard" => Self::Storyboard,
            "critic" => Self::Critic,
            "limit" => Self::Limit,
            "long" => Self::Long,
            _ => return None,
        })
    }
}

type Asked = (String, RequestKind, Option<Duration>);

pub fn request(id: &str, (text, kind, limit): Asked) -> Request {
    Request {
        id: id.to_string(),
        text,
        kind,
        until: limit.map(|limit| Instant::now() + limit),
    }
}

pub fn permission() -> Asked {
    let kind = RequestKind::Permission {
        target:
            "curl -L -o media/evening-theme.wav \\\n  https://music.example.com/evening-theme.wav"
                .to_string(),
        why: Some("It fetches a file from the web into the project.".to_string()),
        can_always: true,
    };
    let text = "Download the music track into the project";
    (text.to_string(), kind, Some(Duration::from_secs(120)))
}

pub fn question() -> Asked {
    let option = |name: &str, detail: &str| (name.to_string(), detail.to_string());
    let kind = RequestKind::Question {
        options: vec![
            option("The coast road", "Starts in motion, 0:00 to 0:03"),
            option("The lighthouse", "Calm, and the place is clear at once"),
            option(
                "Sunset at sea",
                "The strongest colours, but it ends the day",
            ),
        ],
        can_choose_many: false,
        can_write: true,
    };
    ("Which shot should open the film?".to_string(), kind, None)
}

fn plan() -> Plan {
    let fact = |topic: Topic, value: &str| Fact {
        topic,
        value: value.to_string(),
    };
    let beat = |at: usize, title: &str, what: &str, sound: Option<&str>, media: &str| Beat {
        start: at as f64 * 3.5,
        end: (at + 1) as f64 * 3.5,
        title: title.to_string(),
        what: what.to_string(),
        sound: sound.map(str::to_string),
        picture: Some(Still::Shot(media.to_string(), 8.0)),
        assets: Vec::new(),
    };
    Plan {
        film: "One day on the Croatian coast, from the road to blue hour".to_string(),
        facts: vec![
            fact(Topic::Audience, "Friends who are planning the same trip"),
            fact(Topic::Length, "21 seconds, landscape"),
            fact(Topic::Look, "Warm to cool as the day goes on, no zooms"),
            fact(Topic::Never, "Invented places or voice-over"),
        ],
        skills: Vec::new(),
        beats: vec![
            beat(
                0,
                "The coast road",
                "The drone follows the road into the bay.",
                Some("Music fades in"),
                "coast-road",
            ),
            beat(
                1,
                "Sun over the bay",
                "The sun is high, the water still.",
                None,
                "sun-bay",
            ),
            beat(
                2,
                "Shoreline from above",
                "Straight down, waves across the frame.",
                Some("First hit of the music"),
                "shoreline",
            ),
            beat(
                3,
                "The lighthouse",
                "It stands alone on the hill.",
                None,
                "lighthouse",
            ),
            beat(
                4,
                "Sunset at sea",
                "The sun touches the horizon.",
                None,
                "sunset",
            ),
            beat(
                5,
                "Blue hour",
                "Hills go dark, one title names the place.",
                Some("Music fades out"),
                "blue-hour",
            ),
        ],
        is_users: false,
    }
}

fn turn(id: &str, prompt: &str, pieces: Vec<Piece>) -> Turn {
    let seconds = pieces.iter().map(|piece| match piece {
        Piece::Step(step) => step.seconds.unwrap_or_default(),
        _ => 0.0,
    });
    Turn {
        id: id.to_string(),
        agent: "agent-1".to_string(),
        chat: "chat-1-1".to_string(),
        prompt: prompt.to_string(),
        chips: Vec::new(),
        by_user: Vec::new(),
        status: TurnStatus::Done,
        seconds: seconds.sum(),
        pieces,
        change: None,
        copies: Vec::new(),
        model: "Opus 5.6".to_string(),
        spend: 0.0,
    }
}

fn said(text: &str) -> Piece {
    Piece::Text {
        text: text.to_string(),
        live: false,
    }
}

fn first_cut() -> Turn {
    let mut thinking = step(
        "Thought about the order",
        6.0,
        "",
        "Golden hour comes before blue hour, so the shots can follow the light of the day. The \
         road moves, which makes it a better first shot than the still bay.",
    );
    thinking.is_thinking = true;
    let mut look = step(
        "Looked at 6 shots",
        9.0,
        "media_look coast-road sun-bay shoreline lighthouse sunset blue-hour",
        "Every shot is steady. The road has the most movement.",
    );
    look.frames = [
        ("coast-road", 11.0),
        ("sun-bay", 59.0),
        ("shoreline", 24.0),
        ("lighthouse", 9.0),
        ("sunset", 36.0),
        ("blue-hour", 3.0),
    ]
    .map(|(media, at)| (media.to_string(), at))
    .into();
    let pieces = vec![
        Piece::Step(step(
            "Read the timeline",
            1.0,
            "project_read",
            "17 items on 4 tracks, 1:12 long",
        )),
        Piece::Step(look),
        Piece::Step(thinking),
        Piece::Step(step(
            "Cut six shots and set the music",
            8.0,
            "project_edit",
            "7 edits in one step",
        )),
        said(
            "It opens on the coast road and runs 21 seconds: six shots, golden hour to blue hour. The music fades in over the road and out from 0:19.",
        ),
        Piece::Critic(Critic {
            rounds: vec![first_round(), second_round()],
            ..passed()
        }),
    ];
    let prompt = "Cut it down to about 20 seconds. Open on the road, soft music under it.";
    turn("turn-1", prompt, pieces)
}

fn second_round() -> Round {
    let fix = Fix {
        text: "The title stays until 0:02.".to_string(),
        is_seen: true,
    };
    Round {
        number: 2,
        fixes: vec![fix],
        ..passed().rounds.remove(0)
    }
}

fn first_round() -> Round {
    let scores = [
        ("Hook", 6.0),
        ("Readability", 8.0),
        ("Motion", 7.0),
        ("Variety", 7.0),
        ("Sound", 5.0),
    ];
    let finding = |id: &str, text: &str, frame: f64, media: &str, is_required: bool| Finding {
        id: id.to_string(),
        text: text.to_string(),
        seconds: Some(frame / 30.0),
        picture: Some(Still::Shot(media.to_string(), 6.0)),
        is_required,
        is_intended: false,
        is_back: false,
    };
    Round {
        number: 1,
        part: None,
        fixes: Vec::new(),
        scores: scores.map(|(name, score)| (name.to_string(), score)).into(),
        findings: vec![
            finding(
                "finding-a",
                "The music starts at full volume under the first cut.",
                0.0,
                "coast-road",
                true,
            ),
            finding(
                "finding-b",
                "The title over the lighthouse leaves too fast to read.",
                335.0,
                "lighthouse",
                true,
            ),
            finding(
                "finding-c",
                "Two calm shots follow each other.",
                420.0,
                "sunset",
                false,
            ),
        ],
    }
}

/// The seven edits of the first cut.
fn edits() -> Vec<TurnEdit> {
    let lines = [
        ("Trimmed The coast road to 3.5 s", 0.0, "shot-1"),
        ("Trimmed Sun over the bay to 3.5 s", 105.0, "shot-2"),
        ("Trimmed Shoreline from above to 3.5 s", 210.0, "shot-3"),
        ("Trimmed The lighthouse to 3.5 s", 315.0, "shot-4"),
        ("Trimmed Sunset at sea to 3.5 s", 420.0, "shot-5"),
        ("Trimmed Blue hour to 3.5 s", 525.0, "shot-6"),
        ("Set the music to −6 dB, with fades", 0.0, "music-1"),
    ];
    let edit = |(index, (line, frame, item)): (usize, (&str, f64, &str))| TurnEdit {
        id: format!("turn-1-{}", index + 1),
        line: line.to_string(),
        frame: Some(frame),
        item: Some(item.to_string()),
        is_undone: false,
        undo: EditUndo::Stays("The edits after it build on this one".to_string()),
    };
    lines.into_iter().enumerate().map(edit).collect()
}

impl Actors {
    /// Puts the conversation of a scene on stage.
    pub(super) fn set_scene(&self, scene: Scene) {
        match scene {
            Scene::Fresh | Scene::Permission | Scene::Question => {}
            Scene::Talk => self.set_talk(),
            Scene::Critic => {
                self.set_talk();
                self.change_turn("turn-1", |turn| {
                    turn.pieces.pop();
                    turn.pieces.push(Piece::Critic(Critic {
                        status: CriticStatus::ToFix,
                        line: None,
                        rounds: vec![first_round()],
                    }));
                });
            }
            Scene::Storyboard => self.set_storyboard(),
            Scene::Limit => self.set_limit(),
            Scene::Long => self.set_long(),
        }
    }

    fn set_talk(&self) {
        let Some((before, after)) = self.memory.start_from_long_cut() else {
            return;
        };
        let mut first = first_cut();
        first.change = Some(ProjectChange {
            edits: edits(),
            undo: UndoState::Available,
        });
        let revision = self.memory.revision();
        self.change(|stage| {
            stage.count = 1;
            stage.marks.push(Mark {
                turn: first.id.clone(),
                before,
                after,
                revision,
            });
            stage.state.turns.push(Arc::new(first));
            let agent = &mut stage.state.agents[0];
            agent.context = Some(Context {
                window: 200_000.0,
                tools: 38_000.0,
                talk: 82_000.0,
                message: 4_000.0,
                shortened_at: None,
            });
            let mut yesterday = fresh_chat("chat-1-0");
            yesterday.title = "Sort the footage by place".to_string();
            yesterday.when = "Yesterday".to_string();
            agent.chats[0].title = "Cut it down to about 20 seconds".to_string();
            agent.chats[0].when = "Today".to_string();
            agent.chats.insert(0, yesterday);
            let mut old = turn(
                "turn-0",
                "Sort the footage by place",
                vec![said("Six places, from the coast road to Zadar. The names of the clips now say where they are.")],
            );
            old.chat = "chat-1-0".to_string();
            old.seconds = 12.0;
            stage.state.turns.insert(0, Arc::new(old));
        });
    }

    fn set_storyboard(&self) {
        let mut asked = turn(
            "turn-1",
            "Make a 20 second film of the day",
            vec![
                Piece::Step(step(
                    "Looked at 8 shots",
                    11.0,
                    "media_look",
                    "Six of them are steady enough.",
                )),
                said("I tell it in six shots, in the order of the light."),
                Piece::Note(Note {
                    text: "Storyboard with 6 shots".to_string(),
                    offer: Some(Offer::ShowPlan),
                }),
            ],
        );
        asked.status = TurnStatus::Running;
        self.change(|stage| {
            stage.count = 1;
            stage.state.plan = Some(Arc::new(plan()));
            stage.state.turns.push(Arc::new(asked));
            stage.state.agents[0].status = Status::Working;
        });
    }

    fn set_limit(&self) {
        let mut paused = turn(
            "turn-1",
            "Name each place",
            vec![Piece::Step(step(
                "Read the timeline",
                1.0,
                "project_read",
                "17 items",
            ))],
        );
        paused.status = TurnStatus::Running;
        self.change(|stage| {
            stage.count = 1;
            stage.state.turns.push(Arc::new(paused));
            let agent = &mut stage.state.agents[0];
            agent.status = Status::Working;
            agent.queued = Some(Queued {
                text: "Then add captions in the same font".to_string(),
                ..Queued::default()
            });
            agent.now = Some(Now {
                doing: "Paused until the limit resets".to_string(),
                since: Instant::now(),
            });
            agent.context = Some(Context {
                window: 200_000.0,
                tools: 38_000.0,
                talk: 121_000.0,
                message: 6_000.0,
                shortened_at: None,
            });
            agent.trouble = Some(Trouble {
                text:
                    "Claude usage limit reached. This turn continues when it resets in 1 h 12 min."
                        .to_string(),
                help: Some(Help::SwitchModel),
            });
        });
    }

    fn set_long(&self) {
        let chip = Chip {
            kind: ChipKind::Item("shot-6".to_string()),
            label: "Blue hour".to_string(),
            frame: Some(525.0),
            picture: Some(("blue-hour".to_string(), 3.0)),
        };
        let turns = (1..=60).map(|number| {
            let pieces = vec![
                Piece::Step(step("Read the timeline", 1.0, "project_read", "17 items")),
                Piece::Step(step("Moved the title", 2.0, "project_edit", "1 edit")),
                said(&format!(
                    "Done, change {number}. The title now starts at 0:{:02} and keeps clear of \
                     the cut before it.\n\n- Same font and size as the others\n- **One** line on \
                     a phone\n- Out before `0:20`",
                    number % 20
                )),
            ];
            let prompt = format!("Move the last title a little later, take {number}");
            let mut turn = turn(&format!("turn-{number}"), &prompt, pieces);
            turn.chips = (number % 4 == 0)
                .then(|| chip.clone())
                .into_iter()
                .collect();
            if number % 7 == 0 {
                turn.by_user = vec!["Trimmed The lighthouse to 3.5 s".to_string()];
            }
            Arc::new(turn)
        });
        let turns: Vec<_> = turns.collect();
        self.change(|stage| {
            stage.count = turns.len();
            stage.state.turns = turns;
        });
    }
}
