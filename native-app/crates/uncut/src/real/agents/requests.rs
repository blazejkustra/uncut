//! What an agent asks, and the answers on their way back. Only the user gives one.

use std::time::{Duration, Instant};

use jiff::Timestamp;
use uncut_protocol::agent::{
    Approval, BootAsk, CardReply, Question, QuestionAnswer, StoryboardBeat,
};
use uncut_ui::agent::{BrandChange, EditedBeat, Reply, Request, RequestKind};

use super::reader::seen_in;

const PICKS_NEXT: &str = "You choose the screen or window next. Then it counts down from three.";
const COUNTS_DOWN: &str = "Counts down from three, then records. You can stop it any time.";

pub fn request(asked: &Approval) -> Request {
    Request {
        id: asked.id.clone(),
        text: text_of(asked),
        kind: kind_of(asked),
        until: asked.until.as_deref().and_then(instant),
    }
}

fn text_of(asked: &Approval) -> String {
    match &asked.question {
        Some(question) => question.question.clone(),
        None => asked.text.clone(),
    }
}

/// The moment on the clock of this process.
fn instant(time: &str) -> Option<Instant> {
    let time: Timestamp = time.parse().ok()?;
    let left = time.as_millisecond() - Timestamp::now().as_millisecond();
    Some(Instant::now() + Duration::from_millis(u64::try_from(left).unwrap_or(0)))
}

fn kind_of(asked: &Approval) -> RequestKind {
    if let Some(question) = &asked.question {
        return question_of(question);
    }
    if asked.storyboard.is_some() {
        return RequestKind::Storyboard;
    }
    if let Some(edit) = &asked.edit {
        return RequestKind::Edit {
            lines: edit.lines.clone(),
        };
    }
    if let Some(brand) = &asked.brand {
        let changes = brand.changes.iter().map(|change| BrandChange {
            field: change.field.clone(),
            before: listed(&change.before),
            after: listed(&change.after),
        });
        return RequestKind::Brand {
            kit: brand.kit.clone(),
            changes: changes.collect(),
        };
    }
    if let Some(permission) = &asked.permission {
        return RequestKind::Permission {
            target: permission.target.clone(),
            why: permission.why.clone(),
            can_always: permission.always,
        };
    }
    if let Some(screen) = &asked.screen {
        return RequestKind::Start {
            verb: "Record it".to_string(),
            detail: match screen.source {
                Some(_) => COUNTS_DOWN.to_string(),
                None => PICKS_NEXT.to_string(),
            },
            cannot: None,
        };
    }
    if let Some(boot) = &asked.boot {
        return RequestKind::Start {
            verb: "Start it".to_string(),
            detail: starting(boot),
            cannot: None,
        };
    }
    match asked.estimate > 0.0 {
        true => RequestKind::Spend {
            dollars: asked.estimate,
        },
        false => RequestKind::Edit { lines: Vec::new() },
    }
}

fn starting(boot: &BootAsk) -> String {
    let then = match &boot.bundle_id {
        Some(app) => format!("opens {app} and records it"),
        None => "records it".to_string(),
    };
    format!(
        "{} on this Mac. It can take a minute, then the agent {then}.",
        boot.kind
    )
}

fn listed(values: &[String]) -> String {
    match values {
        [] => "nothing".to_string(),
        values => values.join(", "),
    }
}

fn question_of(question: &Question) -> RequestKind {
    let options = question.options.iter();
    let options = options.map(|it| (it.label.clone(), it.detail.clone().unwrap_or_default()));
    RequestKind::Question {
        options: options.collect(),
        can_choose_many: question.multi,
        can_write: question.free_text,
    }
}

/// The shots as the user has them, with what the agent said of those that were there.
fn beats_of(asked: &Approval, edited: Vec<EditedBeat>) -> Vec<StoryboardBeat> {
    let proposed = asked.storyboard.as_ref().map(|it| it.beats.as_slice());
    let proposed = proposed.unwrap_or_default();
    let beats = edited.into_iter().map(|beat| {
        let old = beat.of.and_then(|place| proposed.get(place)).cloned();
        let old = old.unwrap_or_default();
        let is_same = seen_in(&old) == beat.what;
        let (entry, exit) = match is_same {
            true => (old.entry, old.exit),
            false => (beat.what, String::new()),
        };
        StoryboardBeat {
            start: beat.start,
            end: beat.end,
            title: beat.title,
            entry,
            exit,
            ..old
        }
    });
    beats.collect()
}

/// The answer to `asked`. Nothing but a yes allows anything.
pub fn reply(asked: &Approval, reply: Reply) -> CardReply {
    if let Reply::Storyboard {
        is_approved,
        beats,
        note,
    } = reply
    {
        return CardReply {
            id: asked.id.clone(),
            allow: is_approved,
            beats: beats.map(|beats| beats_of(asked, beats)),
            note,
            ..CardReply::default()
        };
    }
    let is_question = asked.question.is_some();
    let has_answer = matches!(reply, Reply::Choices(_) | Reply::Text(_));
    let allow = match &reply {
        Reply::Yes | Reply::Always => !is_question,
        Reply::Choices(_) | Reply::Text(_) => is_question,
        Reply::No | Reply::Skip | Reply::Storyboard { .. } => false,
    };
    let can_always = asked.permission.as_ref().is_some_and(|it| it.always);
    let always = (reply == Reply::Always && can_always).then_some(true);
    let options = asked.question.as_ref().map(|it| it.options.as_slice());
    let answer = has_answer.then(|| match reply {
        Reply::Choices(chosen) => QuestionAnswer {
            choices: labels(options.unwrap_or_default(), &chosen),
            text: None,
        },
        Reply::Text(text) => QuestionAnswer {
            choices: Vec::new(),
            text: Some(text),
        },
        _ => QuestionAnswer {
            choices: Vec::new(),
            text: None,
        },
    });
    CardReply {
        id: asked.id.clone(),
        allow,
        source: None,
        answer: answer.filter(|_| is_question),
        beats: None,
        note: None,
        always,
    }
}

fn labels(options: &[uncut_protocol::agent::Choice], chosen: &[usize]) -> Vec<String> {
    let chosen = chosen.iter().filter_map(|at| options.get(*at));
    chosen.map(|it| it.label.clone()).collect()
}
