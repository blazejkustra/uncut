//! A turn as the chat shows it.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use uncut_protocol::agent as wire;
use uncut_ui::agent::{
    Critic, CriticStatus, EditUndo, Finding, Fix, Help, Note, Offer, Piece, ProjectChange,
    ProjectCopy, Round, Step, StepStatus, Trouble, Turn, TurnEdit, TurnStatus, UndoState,
};

use super::message::read_back;
use super::reader::still;
use crate::models;

/// When each step of a running turn began and how long it took, by its place in the turn.
#[derive(Default)]
pub struct Times(HashMap<(String, usize), Time>);

enum Time {
    Since(Instant),
    Took(Duration),
}

impl Times {
    /// None for a step that nobody watched from its start to its end.
    fn of(&mut self, turn: &wire::Turn, at: usize, is_running: bool) -> Option<f64> {
        let key = (turn.id.clone(), at);
        if is_running {
            self.0
                .entry(key)
                .or_insert_with(|| Time::Since(Instant::now()));
            return Some(0.0);
        }
        if turn.status == wire::TurnStatus::Running && !self.0.contains_key(&key) {
            self.0.insert(key.clone(), Time::Took(Duration::ZERO));
        }
        let time = self.0.get_mut(&key)?;
        if let Time::Since(start) = time {
            *time = Time::Took(start.elapsed());
        }
        match time {
            Time::Took(took) => Some(took.as_secs_f64()),
            Time::Since(_) => None,
        }
    }
}

/// What a turn is shown with that isn't in it.
pub struct Around<'a> {
    pub chat: String,
    pub folder: &'a str,
    pub undo: &'a wire::TurnUndo,
    pub intended: &'a [wire::IntendedFinding],
}

pub fn turn(turn: &wire::Turn, around: &Around, times: &mut Times) -> Turn {
    let is_compact = turn.kind == Some(wire::TurnKind::Compact);
    let mentions = turn.mentions.as_deref().unwrap_or_default();
    let (mut prompt, mut chips) = read_back(&turn.prompt, mentions);
    if is_compact {
        prompt.clear();
    }
    let images = turn.images.iter().flatten().enumerate();
    chips.extend(images.map(|(index, _)| picture(index)));
    Turn {
        id: turn.id.clone(),
        agent: agent_of(turn).to_string(),
        chat: around.chat.clone(),
        prompt,
        chips,
        by_user: turn.note.as_deref().map(edits_in).unwrap_or_default(),
        status: status(turn),
        pieces: pieces(turn, around, times),
        change: change(turn, around.undo),
        copies: turn.copies.iter().map(copy).collect(),
        model: models::name_of(turn.model.as_deref()),
        seconds: turn.seconds.unwrap_or_default(),
        spend: turn.spend.unwrap_or_default(),
    }
}

pub fn agent_of(turn: &wire::Turn) -> &str {
    turn.agent_id.as_deref().unwrap_or(wire::DEFAULT_AGENT)
}

fn picture(index: usize) -> uncut_ui::agent::Chip {
    uncut_ui::agent::Chip {
        kind: uncut_ui::agent::ChipKind::Earlier,
        label: format!("Picture {}", index + 1),
        frame: None,
        picture: None,
    }
}

/// The edits in a note for the agent, without what explains them to it.
fn edits_in(note: &str) -> Vec<String> {
    let lines = note.lines().filter_map(|line| line.strip_prefix("- "));
    lines.map(str::to_string).collect()
}

fn status(turn: &wire::Turn) -> TurnStatus {
    match turn.status {
        wire::TurnStatus::Running => TurnStatus::Running,
        wire::TurnStatus::Done => TurnStatus::Done,
        wire::TurnStatus::Cancelled => TurnStatus::Stopped,
        wire::TurnStatus::Error => TurnStatus::Failed(trouble(turn.error.as_deref())),
    }
}

/// What helps depends on what the service says went wrong.
fn trouble(error: Option<&str>) -> Trouble {
    let Some(error) = error else {
        return Trouble::new(
            "The agent stopped before it was done.",
            Some(Help::TryAgain),
        );
    };
    let says = |words: &[&str]| words.iter().any(|it| error.contains(it));
    if error.starts_with("Couldn't start") && says(&["No such file"]) {
        let name = if says(&["Codex"]) {
            "Codex"
        } else {
            "Claude Code"
        };
        return Trouble::new(format!("{name} isn't on this Mac yet."), Some(Help::SetUp));
    }
    let help = if says(&["limit reached", "no credit", "ran out"]) {
        Help::SwitchModel
    } else if says(&[
        "isn't signed in",
        "sign in again",
        "auth login",
        "codex login",
    ]) {
        Help::SignIn
    } else if says(&["isn't installed", "install.sh", "npm install"]) {
        Help::SetUp
    } else {
        Help::TryAgain
    };
    Trouble::new(error.replace('`', ""), Some(help))
}

fn change(turn: &wire::Turn, undo: &wire::TurnUndo) -> Option<ProjectChange> {
    if turn.edits.is_empty() {
        return None;
    }
    let edits = turn
        .edits
        .iter()
        .flat_map(|edit| lines_of(edit, turn, undo));
    let why = |reason: &Option<String>| {
        let unknown = || "Later edits build on this turn.".to_string();
        reason.clone().unwrap_or_else(unknown)
    };
    let undo = match (undo.state, undo.redo) {
        (wire::UndoState::Undone, Some(wire::RedoState::Blocked)) => {
            UndoState::RedoBlocked(why(&undo.redo_reason))
        }
        (wire::UndoState::Undone, _) => UndoState::Undone,
        (wire::UndoState::Blocked, _) => UndoState::Blocked(why(&undo.reason)),
        (wire::UndoState::Available, _) => UndoState::Available,
        (wire::UndoState::Unavailable, _) => UndoState::Gone(why(&undo.reason)),
        (wire::UndoState::None, _) => {
            let reason = "It can be undone when the agent is done.".to_string();
            UndoState::Gone(undo.reason.clone().unwrap_or(reason))
        }
    };
    Some(ProjectChange {
        edits: edits.collect(),
        undo,
    })
}

fn copy(copy: &wire::TurnCopy) -> ProjectCopy {
    let edits = copy.edits.iter().flat_map(lines_in);
    ProjectCopy {
        dir: copy.dir.clone(),
        name: copy.name.clone(),
        is_new: copy.is_new,
        edits: edits.cloned().collect(),
    }
}

fn lines_in(edit: &wire::TurnEdit) -> &[String] {
    match edit.lines.is_empty() {
        true => std::slice::from_ref(&edit.summary),
        false => edit.lines.as_slice(),
    }
}

/// All that one edit did. Its lines are undone together.
fn lines_of<'a>(
    edit: &'a wire::TurnEdit,
    turn: &wire::Turn,
    undo: &wire::TurnUndo,
) -> impl Iterator<Item = TurnEdit> + 'a {
    let lines = lines_in(edit);
    let is_undone = undo.undone_edits.contains(&edit.revision);
    let has_others = turn.edits.iter().any(|it| it.revision != edit.revision);
    let can_stay = matches!(
        undo.state,
        wire::UndoState::Available | wire::UndoState::Blocked
    );
    let mut needed = undo.needed_edits.iter();
    let needed = needed.find(|it| it.revision == edit.revision);
    let alone = match needed {
        _ if !has_others || !can_stay => EditUndo::WithTurn,
        Some(needed) => EditUndo::Stays(needed.reason.clone()),
        None => EditUndo::Alone,
    };
    lines.iter().enumerate().map(move |(index, line)| TurnEdit {
        id: format!("{}-{index}", edit.revision),
        line: line.clone(),
        frame: None,
        item: None,
        is_undone,
        undo: match index {
            0 => alone.clone(),
            _ => EditUndo::WithTurn,
        },
    })
}

/// The revision of an edit, from the id of one of its lines.
pub fn revision_of(line: &str) -> Option<i64> {
    line.split('-').next()?.parse().ok()
}

fn pieces(turn: &wire::Turn, around: &Around, times: &mut Times) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut critic: Option<Critic> = None;
    for folder in turn.folders.iter().flatten() {
        pieces.push(note(folder_line(folder), None));
    }
    for (at, item) in turn.items.iter().enumerate() {
        match item.kind {
            wire::ItemKind::Text => pieces.push(Piece::Text {
                text: item.text.clone(),
                live: item.live == Some(true),
            }),
            wire::ItemKind::Step | wire::ItemKind::Thinking => {
                pieces.push(Piece::Step(step(turn, at, item, times)));
            }
            wire::ItemKind::Card => match item.card.as_deref() {
                Some(card) if card.kind == wire::CardKind::Review => {
                    pieces.extend(review(turn, at, card, around, &mut critic));
                }
                Some(card) => pieces.extend(card_piece(item, card)),
                None => {}
            },
        }
    }
    pieces.extend(critic.map(Piece::Critic));
    pieces.extend(compacted(turn));
    pieces.extend(turn.cleanup.as_ref().and_then(cleaned));
    pieces
}

fn note(text: String, offer: Option<Offer>) -> Piece {
    Piece::Note(Note { text, offer })
}

fn counted(count: usize, thing: &str) -> String {
    match count {
        1 => format!("1 {thing}"),
        many => format!("{many} {thing}s"),
    }
}

fn folder_line(folder: &wire::ListedFolder) -> String {
    match &folder.problem {
        Some(problem) => format!("{} couldn't be read: {problem}", folder.path),
        None => format!("Found {} in {}", counted(folder.files, "file"), folder.path),
    }
}

fn step(turn: &wire::Turn, at: usize, item: &wire::TurnItem, times: &mut Times) -> Step {
    let is_thinking = item.kind == wire::ItemKind::Thinking;
    let is_running =
        turn.status == wire::TurnStatus::Running && (item.is_running() || item.live == Some(true));
    let status = match item.status {
        _ if is_running => StepStatus::Running,
        Some(wire::StepStatus::Error) => StepStatus::Failed,
        _ => StepStatus::Done,
    };
    let (done, result) = match is_thinking {
        true => ("Thought about it".to_string(), item.text.clone()),
        false => (item.text.clone(), item.result.clone().unwrap_or_default()),
    };
    Step {
        done,
        status,
        seconds: times.of(turn, at, is_running),
        input: String::new(),
        result: item.error.clone().unwrap_or(result),
        is_thinking,
        frames: Vec::new(),
        steps: Vec::new(),
    }
}

fn card_piece(item: &wire::TurnItem, card: &wire::ItemCard) -> Option<Piece> {
    let answered = |question: &str, answer: &str| Piece::Answered {
        question: question.to_string(),
        answer: answer.to_string(),
    };
    match card.kind {
        wire::CardKind::Question => {
            let question = &card.question.as_ref()?.question;
            let answer = card.answer.as_ref().map(|answer| {
                let own = answer.text.iter().cloned();
                let all: Vec<String> = answer.choices.iter().cloned().chain(own).collect();
                all.join(", ")
            });
            let answer = answer.filter(|it| !it.is_empty());
            let outcome = card.outcome.as_deref()?;
            Some(answered(
                question,
                &answer.unwrap_or_else(|| in_words(outcome)),
            ))
        }
        wire::CardKind::Brief => {
            let film = &card.brief.as_ref()?.film;
            Some(note(format!("Brief: {film}"), Some(Offer::ShowPlan)))
        }
        wire::CardKind::Storyboard => {
            let beats = counted(card.storyboard.as_ref()?.beats.len(), "shot");
            let outcome = card.outcome.as_deref();
            let outcome = outcome.map(|it| format!(", {}", in_words(it).to_lowercase()));
            let text = format!("Storyboard with {beats}{}", outcome.unwrap_or_default());
            Some(note(text, Some(Offer::ShowPlan)))
        }
        wire::CardKind::Brand => {
            let text = card.text.as_deref().unwrap_or(&item.text);
            match card.outcome.as_deref() {
                Some(outcome) => Some(answered(text, &in_words(outcome))),
                None => (!text.is_empty()).then(|| note(text.to_string(), None)),
            }
        }
        wire::CardKind::Review => None,
    }
}

fn in_words(outcome: &str) -> String {
    match outcome {
        "answered" => "Answered",
        "skipped" => "Skipped",
        "approved" => "Approved",
        "declined" => "Not approved",
        "auto" => "Decided by the agent",
        other => other,
    }
    .to_string()
}

fn compacted(turn: &wire::Turn) -> Option<Piece> {
    let is_asked = turn.kind == Some(wire::TurnKind::Compact);
    let Some(done) = &turn.compacted else {
        let runs = is_asked && turn.status == wire::TurnStatus::Running;
        return runs.then(|| note("Compacting the chat".to_string(), None));
    };
    let tokens = done.before.zip(done.after).map(|(before, after)| {
        let thousands = |tokens: f64| format!("{}k", (tokens / 1000.0).round());
        format!(", {} to {} tokens", thousands(before), thousands(after))
    });
    let tokens = tokens.unwrap_or_default();
    Some(match is_asked {
        true => note(format!("Compacted the chat{tokens}"), None),
        false => note(
            format!("The chat got long and was compacted{tokens}. The agent keeps a summary."),
            None,
        ),
    })
}

fn cleaned(cleanup: &wire::Cleanup) -> Option<Piece> {
    let mut parts = Vec::new();
    if !cleanup.graphics.is_empty() {
        parts.push(counted(cleanup.graphics.len(), "unused graphic"));
    }
    if !cleanup.tracks.is_empty() {
        parts.push(counted(cleanup.tracks.len(), "empty track"));
    }
    if parts.is_empty() {
        return None;
    }
    let what = parts.join(" and ");
    let is_back = cleanup.restored == Some(true);
    let can_come_back = !cleanup.graphics.is_empty() && !is_back;
    let text = match is_back {
        true => format!("Brought back {what}"),
        false => format!("Cleaned up {what}"),
    };
    Some(note(text, can_come_back.then_some(Offer::BringBack)))
}

/// The rounds of a turn come together in one piece.
fn review(
    turn: &wire::Turn,
    at: usize,
    card: &wire::ItemCard,
    around: &Around,
    critic: &mut Option<Critic>,
) -> Option<Piece> {
    let runs = card.critic.as_ref();
    let is_running = runs.is_some_and(|run| run.status == wire::CriticStatus::Running)
        && turn.status == wire::TurnStatus::Running;
    if card.review.is_none() && !is_running {
        let line = runs.map(|run| match run.status {
            wire::CriticStatus::Running => "The critic was stopped.".to_string(),
            _ => run.line.clone(),
        });
        return line
            .filter(|it| !it.is_empty())
            .map(|line| note(line, None));
    }
    let critic = critic.get_or_insert_with(|| Critic {
        status: CriticStatus::Running,
        rounds: Vec::new(),
        line: None,
    });
    critic.line = runs.map(|run| run.line.clone()).filter(|it| !it.is_empty());
    critic.status = match card.review.as_ref().map(|it| it.passed) {
        None => CriticStatus::Running,
        Some(true) => CriticStatus::Passed,
        Some(false) => CriticStatus::ToFix,
    };
    let review = card.review.as_ref();
    let rounds = review.map(|review| round(&turn.id, at, review, around));
    critic.rounds.extend(rounds);
    None
}

fn round(turn: &str, at: usize, review: &wire::Review, around: &Around) -> Round {
    let scores = &review.scores;
    let scores = [
        ("Hook", scores.hook),
        ("Readability", scores.readability),
        ("Motion", scores.motion),
        ("Variety", scores.variety),
        ("Sound", scores.sound),
        ("Brand", scores.brand),
    ];
    let scores = scores
        .into_iter()
        .filter_map(|(name, score)| Some((name.to_string(), score?)));
    let marks = marks_of(review);
    let findings = marks.into_iter().enumerate().map(|(index, mark)| Finding {
        id: format!("{turn}/{at}/{index}"),
        text: match &mark.fix {
            Some(fix) => format!("{} {fix}", ended(&mark.what)),
            None => mark.what.clone(),
        },
        seconds: mark.from,
        picture: mark.still.as_deref().map(|name| still(around.folder, name)),
        is_required: mark.is_required,
        is_intended: around.intended.iter().any(|it| mark.is_covered_by(it)),
        is_back: mark.is_back,
    });
    let fixes = review.fixes.iter().flatten().map(|fix| Fix {
        text: fix.what.clone(),
        is_seen: fix.verified,
    });
    let part = review.range.as_ref().map(|range| {
        let named = range.marker.clone();
        named.unwrap_or_else(|| "a part of the film".to_string())
    });
    Round {
        number: review.round as usize,
        part,
        fixes: fixes.collect(),
        scores: scores.collect(),
        findings: findings.collect(),
    }
}

pub fn ended(text: &str) -> String {
    match text.ends_with(['.', '!', '?']) {
        true => text.to_string(),
        false => format!("{text}."),
    }
}

/// A finding as the user can mark it.
#[derive(Clone, Debug)]
pub struct Mark {
    pub kind: String,
    pub what: String,
    pub from: Option<f64>,
    pub to: Option<f64>,
    fix: Option<String>,
    still: Option<String>,
    is_required: bool,
    is_back: bool,
}

/// How far a finding may move between two rounds and still be the same one.
const SLACK: f64 = 1.0;

impl Mark {
    pub fn is_covered_by(&self, intended: &wire::IntendedFinding) -> bool {
        if intended.kind != self.kind {
            return false;
        }
        let (Some(at), Some(from)) = (self.from, intended.from) else {
            return self.from.is_none() && intended.from.is_none();
        };
        let end = self.to.unwrap_or(at).max(at);
        end >= from - SLACK && at <= intended.to.unwrap_or(from) + SLACK
    }
}

/// The findings of a round in the order they are shown.
fn marks_of(review: &wire::Review) -> Vec<Mark> {
    let mark = |kind: String, what: &str, from: Option<f64>, to: Option<f64>| Mark {
        kind,
        what: what.to_string(),
        from,
        to: from.map(|from| to.unwrap_or(from).max(from)),
        fix: None,
        still: None,
        is_required: false,
        is_back: false,
    };
    let blockers = review.blockers.iter().flatten().map(|it| Mark {
        fix: it.fix.clone(),
        still: it.still.clone(),
        is_required: true,
        is_back: it.unresolved == Some(true),
        ..mark(
            it.rule.clone().unwrap_or(it.kind.clone()),
            &it.what,
            it.at,
            it.to,
        )
    });
    let defects = review.defects.iter().map(|it| {
        let kind = it.rule.clone().or(it.kind.clone());
        let kind = kind.unwrap_or_else(|| "defect".to_string());
        Mark {
            fix: it.fix.clone(),
            still: it.still.clone(),
            is_back: it.unresolved == Some(true),
            ..mark(kind, &it.what, Some(it.at), it.to)
        }
    });
    blockers.chain(defects).collect()
}

/// The finding behind the id that `round` gave it.
pub fn mark(turn: &wire::Turn, finding: &str) -> Option<Mark> {
    let place = finding.strip_prefix(&turn.id)?.strip_prefix('/')?;
    let (at, index) = place.split_once('/')?;
    let card = turn.items.get(at.parse::<usize>().ok()?)?.card.as_ref()?;
    let marks = marks_of(card.review.as_ref()?);
    marks.into_iter().nth(index.parse().ok()?)
}
