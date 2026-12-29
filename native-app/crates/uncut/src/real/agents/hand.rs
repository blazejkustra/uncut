//! What an agent touches, from the service's cursor to where its pointer goes.

use uncut_protocol::agent::{self as wire, CursorPlace, ItemPart};
use uncut_ui::agent::{Hand, Helper, Part, Stop, Whereabouts};

use super::turns::agent_of;

pub fn hand(agent: &wire::AgentInfo, state: &wire::AgentState) -> Hand {
    let mut turns = state.turns.iter().rev().map(|held| &held.turn);
    let latest = turns.find(|turn| agent_of(turn) == agent.id);
    let edits = latest.iter().flat_map(|turn| &turn.edits);
    let stops = agent.cursor.iter().flat_map(|cursor| {
        cursor.stops.iter().map(|stop| Stop {
            number: (cursor.turn_id.clone(), stop.seq),
            at: whereabouts(&stop.target),
        })
    });
    let helpers = agent.cursor.iter().flat_map(|cursor| {
        cursor.children.iter().map(|child| Helper {
            id: child.id.clone(),
            name: child.label.clone(),
            at: child.target.as_ref().map(whereabouts),
        })
    });
    Hand {
        helpers: helpers.collect(),
        stops: stops.collect(),
        revisions: edits
            .filter_map(|edit| u64::try_from(edit.revision).ok())
            .collect(),
    }
}

fn whereabouts(target: &wire::CursorTarget) -> Whereabouts {
    let found = match target.kind {
        CursorPlace::Item => target.item.as_ref().map(|id| Whereabouts::Item {
            id: id.clone(),
            part: part_of(target),
            until_then: target.frame.map(|frame| (target.track.clone(), frame)),
        }),
        CursorPlace::Time => target.frame.map(|frame| match target.preview {
            Some(true) => Whereabouts::Picture(frame, target.end.unwrap_or(frame + 1.0)),
            _ => Whereabouts::Time(frame, target.end),
        }),
        CursorPlace::Track => target.track.clone().map(Whereabouts::Track),
        CursorPlace::Words => Some(Whereabouts::Words {
            item: target.item.clone(),
            media: target.media.clone(),
            first: target.from.map(|word| word as usize),
        }),
        CursorPlace::Stay => Some(Whereabouts::Same),
        CursorPlace::Park => None,
    };
    found.unwrap_or(Whereabouts::Away)
}

fn part_of(target: &wire::CursorTarget) -> Part {
    match (target.offset, target.at) {
        (Some(offset), _) => Part::At(offset),
        (None, Some(ItemPart::Start)) => Part::Start,
        (None, Some(ItemPart::End)) => Part::End,
        (None, _) => Part::Middle,
    }
}
