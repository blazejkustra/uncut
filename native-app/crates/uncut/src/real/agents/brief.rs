//! The brief between the server's file and the words on the plan page.

use uncut_protocol::agent as wire;
use uncut_ui::agent::{Fact, Topic, lines};

pub fn facts(brief: &wire::Brief) -> Vec<Fact> {
    let value = |topic: Topic| match topic {
        Topic::Film => brief.film.clone(),
        Topic::Kind => brief.kind.clone().unwrap_or_default(),
        Topic::Audience => brief.audience.clone(),
        Topic::Length => brief.duration.clone(),
        Topic::Shape => brief.formats.join("\n"),
        Topic::Look => brief.visual.clone(),
        Topic::Assets => brief.assets.join("\n"),
        Topic::Never => brief.hard_lines.join("\n"),
        Topic::Delivers => brief.deliverables.join("\n"),
        Topic::Notes => brief.notes.clone().unwrap_or_default(),
    };
    let facts = Topic::ALL.into_iter().map(|topic| Fact {
        topic,
        value: value(topic),
    });
    facts.collect()
}

/// The brief as the user wrote it. What the page doesn't show stays as it was.
pub fn written(facts: Vec<Fact>, mut brief: wire::Brief) -> wire::Brief {
    for Fact { topic, value } in facts {
        let list = || lines(&value).map(str::to_string).collect();
        let some = || Some(value.clone()).filter(|value| !value.is_empty());
        match topic {
            Topic::Film => brief.film = value,
            Topic::Kind => brief.kind = some(),
            Topic::Audience => brief.audience = value,
            Topic::Length => brief.duration = value,
            Topic::Shape => brief.formats = list(),
            Topic::Look => brief.visual = value,
            Topic::Assets => brief.assets = list(),
            Topic::Never => brief.hard_lines = list(),
            Topic::Delivers => brief.deliverables = list(),
            Topic::Notes => brief.notes = some(),
        }
    }
    brief
}
