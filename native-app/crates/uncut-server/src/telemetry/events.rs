//! Everything that may be told. An event is made of counts, switches and fixed words, so nothing
//! that a user wrote or named fits into one.

use std::time::Duration;

use serde_json::{Value, json};
use uncut_agent::hosts::TurnEnd;
use uncut_protocol::agent::TurnStatus;
use uncut_protocol::{ExportCodec, ExportJob, ExportPhase};

use crate::exports::Stage;

const LONGEST: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub name: &'static str,
    pub facts: Vec<(&'static str, Value)>,
}

fn milliseconds(time: Duration) -> Value {
    json!(time.min(LONGEST).as_millis() as u64)
}

pub fn started(is_headless: bool) -> Event {
    Event {
        name: "app:start",
        facts: vec![("headless", json!(is_headless))],
    }
}

/// A job that is over.
pub fn exported(job: &ExportJob, lasted: Duration, failed_at: Stage) -> Event {
    let lasted = ("duration_ms", milliseconds(lasted));
    match job.phase {
        ExportPhase::Done => {
            let range = job.range.is_some();
            let subtitles = job.subtitles_file.is_some() || job.subtitle_track.is_some();
            let encoder = job.encoder.map(|it| json!(it)).unwrap_or_default();
            Event {
                name: "export:complete",
                facts: vec![
                    lasted,
                    ("output_ms", json!((job.seconds * 1000.0).round() as u64)),
                    ("quality", json!(job.quality)),
                    ("codec", json!(job.codec.unwrap_or(ExportCodec::H264))),
                    ("encoder", encoder),
                    ("width", json!(job.width.round() as u64)),
                    ("height", json!(job.height.round() as u64)),
                    ("fps", json!(job.fps.round() as u64)),
                    ("range", json!(range)),
                    ("subtitles", json!(subtitles)),
                ],
            }
        }
        ExportPhase::Cancelled => Event {
            name: "export:cancel",
            facts: vec![lasted],
        },
        _ => Event {
            name: "export:fail",
            facts: vec![("code", json!(failed_at)), lasted],
        },
    }
}

/// A turn of an agent that is over.
pub fn turned(turn: &TurnEnd<'_>) -> Vec<Event> {
    let has_failed = !matches!(turn.status, TurnStatus::Done | TurnStatus::Cancelled);
    let outcome = match has_failed {
        true => TurnStatus::Error,
        false => turn.status,
    };
    let mut events = vec![Event {
        name: "agent:turn",
        facts: vec![
            ("outcome", json!(outcome)),
            ("duration_ms", milliseconds(turn.lasted)),
            ("edits", json!(turn.edits)),
            ("steps", json!(turn.steps)),
        ],
    }];
    events.extend(has_failed.then(|| Event {
        name: "agent:fail",
        facts: vec![("code", json!(fail_code(turn.error.unwrap_or_default())))],
    }));
    events
}

/// The kind of an error, from the sentence about it.
fn fail_code(error: &str) -> &'static str {
    const KINDS: [(&str, &[&str]); 7] = [
        ("usage-limit", &["usage limit"]),
        ("overloaded", &["overloaded", "529"]),
        ("rate-limit", &["rate limit", "429"]),
        (
            "signed-out",
            &["signed in", "log in", "login", "invalid api key"],
        ),
        ("start", &["couldn't start"]),
        ("connection", &["couldn't reach"]),
        ("busy", &["still on the last message"]),
    ];
    let error = error.to_lowercase();
    let is_it = |words: &[&str]| words.iter().any(|word| error.contains(word));
    let kind = KINDS.iter().find(|(_, words)| is_it(words));
    kind.map_or("other", |(kind, _)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_turn_tells_the_kind_and_no_words() {
        let error = "Claude Code couldn't start: /Users/ana/secret film.uncut";
        let events = turned(&TurnEnd {
            status: TurnStatus::Error,
            error: Some(error),
            lasted: Duration::from_secs(3),
            edits: 2,
            steps: 5,
        });
        assert_eq!(events[1].facts, [("code", json!("start"))]);
        assert!(!format!("{events:?}").contains("secret"));
        assert_eq!(fail_code("You've hit your usage limit."), "usage-limit");
        assert_eq!(fail_code("Something else"), "other");
    }
}
