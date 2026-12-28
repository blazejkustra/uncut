use serde_json::{Value, json};
use uncut_compat::text::trim;
use uncut_protocol::agent::{CardKind, Choice, ItemCard, Question, QuestionAnswer};

use super::{Arguments, Call, ToolAnswer};
use crate::js::head;
use crate::team::{Asks, Patience, Verdict};

const MOST_OPTIONS: usize = 6;
const GO_ON: &str = "Don't invent what was asked about: go on with what you know (one of the options you offered, said in one line), or leave that part undone and say so in the reply's first sentence, or stop and ask in your reply. Never pick something you didn't offer.";

pub async fn ask(call: Call) -> ToolAnswer {
    let question = match question_of(&call.arguments) {
        Ok(question) => question,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let asked = question.clone();
    let (asks, patience) = (Asks::Question, Patience::Question);
    let answer = call
        .caller
        .ask(asks, &question.question, patience, move |card| {
            card.question = Some(asked)
        });
    let answer = match answer.await {
        Ok(answer) => answer,
        Err(why) => return ToolAnswer::value(&json!({ "answered": false, "message": why })),
    };
    let given = answer
        .reply
        .answer
        .filter(|_| answer.verdict == Verdict::Allowed);
    let given = given.map(|given| cleaned(&question, given));
    if let Some(typed) = given.as_ref().and_then(|given| given.text.as_ref()) {
        call.caller.note_answer(typed).await;
    }
    let mut card = ItemCard::new(CardKind::Question);
    card.outcome = Some(
        if given.is_some() {
            "answered"
        } else {
            "skipped"
        }
        .to_string(),
    );
    card.question = Some(question.clone());
    card.answer = given
        .clone()
        .filter(|given| !given.choices.is_empty() || given.text.is_some());
    call.caller.add_card(card, question.question).await;
    ToolAnswer::value(&in_words(answer.verdict, given))
}

fn question_of(arguments: &Arguments) -> Result<Question, &'static str> {
    let text =
        |value: &Value, length: usize| head(trim(value.as_str().unwrap_or_default()), length);
    let of = |key: &str| arguments.get(key).unwrap_or(&Value::Null);
    let question = text(of("question"), 400);
    if question.is_empty() {
        return Err("question is the question to ask, in plain words.");
    }
    let asked = of("options")
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    if asked.len() > MOST_OPTIONS {
        return Err("Give at most 6 options.");
    }
    let options = asked.iter().map(|option| match option {
        Value::String(_) => (text(option, 80), String::new()),
        _ => (text(&option["label"], 80), text(&option["detail"], 200)),
    });
    let options = options
        .filter(|(label, _)| !label.is_empty())
        .map(|(label, detail)| Choice {
            label,
            detail: Some(detail).filter(|detail| !detail.is_empty()),
        });
    let options: Vec<_> = options.collect();
    Ok(Question {
        question,
        multi: of("multi") == true && options.len() > 1,
        free_text: of("freeText") != false || options.is_empty(),
        options,
    })
}

/// Only options that were offered count.
fn cleaned(question: &Question, answer: QuestionAnswer) -> QuestionAnswer {
    let is_offered = |choice: &String| {
        question
            .options
            .iter()
            .any(|option| option.label == *choice)
    };
    let text = answer.text.map(|text| trim(&text).to_string());
    QuestionAnswer {
        choices: answer.choices.into_iter().filter(is_offered).collect(),
        text: text.filter(|text| !text.is_empty()),
    }
}

fn in_words(verdict: Verdict, given: Option<QuestionAnswer>) -> Value {
    if verdict == Verdict::Stopped {
        return json!({ "answered": false, "message": "The turn was stopped." });
    }
    let Some(given) = given else {
        let message = match verdict {
            Verdict::TimedOut => "Nobody answered the question in 15 minutes.",
            _ => "The user skipped the question.",
        };
        return json!({ "answered": false, "message": message, "next": GO_ON });
    };
    let mut answer = json!({ "answered": true });
    if !given.choices.is_empty() {
        answer["choices"] = given.choices.into();
    }
    if let Some(text) = given.text {
        answer["text"] = text.into();
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(arguments: Value) -> Result<Question, &'static str> {
        question_of(arguments.as_object().unwrap())
    }

    #[test]
    fn a_question_without_options_takes_any_words() {
        let question =
            asked(json!({ "question": " Which? ", "freeText": false, "multi": true })).unwrap();
        assert_eq!(question.question, "Which?");
        assert!(question.free_text && !question.multi);
        assert!(asked(json!({ "question": " " })).is_err());
        assert!(
            asked(json!({ "question": "a", "options": ["1", "2", "3", "4", "5", "6", "7"] }))
                .is_err()
        );
    }

    #[test]
    fn an_answer_that_was_not_offered_is_left_out() {
        let question =
            asked(json!({ "question": "a", "options": ["Blue", { "label": "Red" }] })).unwrap();
        let answer = QuestionAnswer {
            choices: vec!["Red".to_string(), "Green".to_string()],
            text: Some("  ".to_string()),
        };
        let words = in_words(Verdict::Allowed, Some(cleaned(&question, answer)));
        assert_eq!(words, json!({ "answered": true, "choices": ["Red"] }));
    }
}
