//! Turns as they are read back. What can't be read is left out, never the whole chat.

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use uncut_protocol::agent::{
    CardKind, Choice, Cleanup, Compacted, ItemCard, ItemKind, ListedFolder, MentionLabel, Question,
    QuestionAnswer, StepStatus, Turn, TurnCopy, TurnEdit, TurnItem, TurnKind, TurnStatus,
};

use super::{LONGEST_RESULT, end_cut_off};
use crate::js::head;
use crate::plan;

const MOST_FOLDERS: usize = 16;
const MOST_GRAPHICS: usize = 200;

/// None when it isn't a turn.
pub fn turn(value: &Value) -> Option<Turn> {
    let text = |key: &str| value[key].as_str().map(str::to_string);
    let mut turn = Turn {
        id: text("id")?,
        prompt: text("prompt")?,
        started_at: text("startedAt")?,
        status: typed(&value["status"])?,
        items: list(&value["items"])
            .into_iter()
            .flatten()
            .filter_map(item)
            .collect(),
        edits: readable::<TurnEdit>(&value["edits"]).unwrap_or_default(),
        copies: readable::<TurnCopy>(&value["copies"]).unwrap_or_default(),
        mentions: readable::<MentionLabel>(&value["mentions"]),
        images: texts(&value["images"], plan::is_image_name),
        model: text("model"),
        note: text("note"),
        folders: readable::<ListedFolder>(&value["folders"]).map(|mut folders| {
            folders.truncate(MOST_FOLDERS);
            folders
        }),
        finished_at: text("finishedAt"),
        error: text("error"),
        seconds: value["seconds"].as_f64(),
        undone_at: text("undoneAt"),
        redone_at: text("redoneAt"),
        kind: typed::<TurnKind>(&value["kind"]),
        compacted: value["compacted"]
            .is_object()
            .then(|| compacted(&value["compacted"])),
        spend: value["spend"].as_f64().filter(|spend| *spend > 0.0),
        graphics: texts(&value["graphics"], |_| true).map(|mut names| {
            names.drain(..names.len().saturating_sub(MOST_GRAPHICS));
            names
        }),
        cleanup: value["cleanup"]
            .is_object()
            .then(|| cleanup(&value["cleanup"])),
        agent_id: text("agentId"),
        thread_start: text("threadStart"),
    };
    let was_running = turn.status == TurnStatus::Running;
    end_cut_off(&mut turn);
    if was_running {
        turn.items
            .iter_mut()
            .filter(|item| item.is_running())
            .for_each(fail);
    }
    Some(turn)
}

fn fail(item: &mut TurnItem) {
    item.status = Some(StepStatus::Error);
}

fn typed<T: DeserializeOwned>(value: &Value) -> Option<T> {
    T::deserialize(value).ok()
}

fn list(value: &Value) -> Option<&Vec<Value>> {
    value.as_array()
}

/// The entries that are what they should be. None without a list.
fn readable<T: DeserializeOwned>(value: &Value) -> Option<Vec<T>> {
    Some(list(value)?.iter().filter_map(typed).collect())
}

fn texts(value: &Value, is_good: fn(&str) -> bool) -> Option<Vec<String>> {
    let texts = list(value)?.iter().filter_map(Value::as_str);
    Some(
        texts
            .filter(|text| is_good(text))
            .map(str::to_string)
            .collect(),
    )
}

/// Without what only a running step has.
fn item(value: &Value) -> Option<TurnItem> {
    let text = |key: &str| value[key].as_str().map(str::to_string);
    let kind = typed::<ItemKind>(&value["kind"])?;
    let card = match kind {
        ItemKind::Card => Some(Box::new(card(value["card"].as_object()?))),
        _ => None,
    };
    let status = typed::<StepStatus>(&value["status"]);
    let status = status.map(|status| match status {
        StepStatus::Running => StepStatus::Error,
        ended => ended,
    });
    Some(TurnItem {
        tool: text("tool"),
        status,
        error: text("error"),
        result: text("result").map(|result| head(&result, LONGEST_RESULT)),
        card,
        ..TurnItem::text(kind, text("text")?)
    })
}

fn card(card: &Map<String, Value>) -> ItemCard {
    let at = |key: &str| card.get(key).unwrap_or(&Value::Null);
    let text = |key: &str| at(key).as_str().map(str::to_string);
    let kind = typed::<CardKind>(at("type")).unwrap_or(CardKind::Brand);
    ItemCard {
        question: question(at("question")),
        answer: at("answer").is_object().then(|| QuestionAnswer {
            choices: texts(&at("answer")["choices"], |_| true).unwrap_or_default(),
            text: at("answer")["text"].as_str().map(str::to_string),
        }),
        outcome: text("outcome"),
        brief: plan::brief(at("brief")),
        storyboard: plan::storyboard(at("storyboard")),
        review: plan::review(at("review")),
        text: text("text"),
        ..ItemCard::new(kind)
    }
}

fn question(value: &Value) -> Option<Question> {
    Some(Question {
        question: value["question"].as_str()?.to_string(),
        options: readable::<Choice>(&value["options"]).unwrap_or_default(),
        multi: value["multi"] == true,
        free_text: value["freeText"] != false,
    })
}

fn compacted(value: &Value) -> Compacted {
    Compacted {
        trigger: value["trigger"].as_str().unwrap_or("auto").to_string(),
        before: value["before"].as_f64(),
        after: value["after"].as_f64(),
    }
}

fn cleanup(value: &Value) -> Cleanup {
    Cleanup {
        graphics: texts(&value["graphics"], |_| true).unwrap_or_default(),
        tracks: texts(&value["tracks"], |_| true).unwrap_or_default(),
        restored: (value["restored"] == true).then_some(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_turn_cut_off_by_a_quit_says_so() {
        let saved = json!({
            "id": "turn-1", "prompt": "Trim it", "startedAt": "2026-01-01T00:00:00.000Z", "status": "running",
            "items": [
                { "kind": "step", "text": "Read", "tool": "Read", "status": "running", "doing": "Reading" },
                { "kind": "text", "text": "Hi", "live": true },
                { "kind": "nonsense", "text": "" },
            ],
            "edits": [{ "revision": 3, "summary": "Trim", "lines": [] }, 7],
        });
        let turn = turn(&saved).unwrap();
        assert_eq!(turn.status, TurnStatus::Error);
        assert!(turn.error.unwrap().starts_with("Interrupted"));
        assert_eq!((turn.items.len(), turn.edits.len()), (2, 1));
        assert_eq!(turn.items[0].status, Some(StepStatus::Error));
        assert_eq!((&turn.items[0].doing, turn.items[1].live), (&None, None));
    }

    #[test]
    fn a_question_without_a_flag_takes_free_words() {
        let card = json!({ "type": "question", "question": { "question": "Which?", "options": [{ "label": "A" }, {}] } });
        let card = self::card(card.as_object().unwrap());
        let question = card.question.unwrap();
        assert!(question.free_text && !question.multi);
        assert_eq!(question.options.len(), 1);
    }
}
