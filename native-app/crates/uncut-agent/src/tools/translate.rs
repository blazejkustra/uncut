//! `captions_translate`: the captions in another language, in parts, by the agent itself.

use std::collections::HashSet;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::captions::{
    LanguagePlace, TranslationCard, TranslationState, checked_language, language_name,
};
use uncut_core::few::first_few;
use uncut_core::plan::{Desk, Plan};
use uncut_model::{Id, Project};
use uncut_protocol::agent::TurnEdit;
use uncut_store::EditingSession;

use super::arguments::{given, text, texts};
use super::made::{Edited, Editor};
use super::{Call, ToolAnswer};
use crate::hosts::{Edit, Heard};

/// Cards in one answer.
const PART: usize = 60;
const MOST_NAMED: usize = 12;
const NO_CAPTIONS: &str =
    "The film has no captions to translate. Make them in the spoken language first: captions_make.";
const REFUSED: &str =
    "Nothing was translated. Call captions_translate again (it plans on the newest project).";
const HOW: &str = "Translate each card and send them all in one call: cards [{card, text}] with these ids. Translate what is meant, in whole natural sentences; room is how many letters can be read while the card shows, so shorten where a translation is longer. The app splits a text into the cards of the picture. Frames are the edit's.";
const DONE: &str = "Everything is translated. show puts the language in the picture (\"instead\" or \"below\"); without it it's in files only.";
const TOO_LONG: &str = "These are longer than can be read in their time. Say it shorter and send those cards again, where you can.";

/// What a call asks for.
struct Request {
    language: &'static str,
    item: Option<Id>,
    texts: Vec<(String, String)>,
    /// Only these cards.
    only: Option<Vec<String>>,
    place: Option<LanguagePlace>,
}

/// The captions that are translated, and their cards.
struct Work {
    item: Id,
    cards: Vec<TranslationCard>,
    part: Vec<TranslationCard>,
    left: usize,
}

pub async fn translate(call: Call) -> ToolAnswer {
    let request = match read(&call) {
        Ok(request) => request,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let work = match Work::new(&call.view.project, &request) {
        Ok(work) => work,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let spoken = spoken_language(&call, &work.item).await;
    if spoken.as_deref() == Some(request.language) {
        return ToolAnswer::refused(format!(
            "The captions are spoken in {} already.",
            language_name(request.language)
        ));
    }
    let has_place = request.place.is_some() && work.left == 0;
    if request.texts.is_empty() && !has_place {
        return ToolAnswer::value(&work.answer(&request, spoken.as_deref()));
    }
    let make = move |session: &mut EditingSession, by: &Editor| {
        put_in(session, by, &request, spoken.as_deref())
    };
    call.caller.edit(Box::new(make)).await
}

fn read(call: &Call) -> Result<Request, String> {
    let arguments = &call.arguments;
    let language = text(arguments, "language");
    let language = language.ok_or("language must be a code like \"en\" or \"pl\".")?;
    let cards = match given(arguments, "cards") {
        None => Vec::new(),
        Some(cards) => {
            let cards = cards.as_array().filter(|cards| !cards.is_empty());
            let cards =
                cards.ok_or("cards must be a list like [{\"card\":\"w12\",\"text\":\"…\"}].")?;
            cards.iter().map(read_card).collect::<Result<_, _>>()?
        }
    };
    let mut seen = HashSet::new();
    if let Some((twice, _)) = cards.iter().find(|(card, _)| !seen.insert(card)) {
        return Err(format!("Card {twice} is there twice."));
    }
    let place = match given(arguments, "show").map(Value::as_str) {
        None => None,
        Some(Some("instead")) => Some(LanguagePlace::Alone),
        Some(Some("below")) => Some(LanguagePlace::Below),
        Some(Some("no")) => Some(LanguagePlace::Hidden),
        Some(_) => return Err("show must be \"instead\", \"below\" or \"no\".".into()),
    };
    Ok(Request {
        language: checked_language(language)?.code,
        item: text(arguments, "item").map(str::to_owned),
        texts: cards,
        only: texts(arguments, "only").filter(|only| !only.is_empty()),
        place,
    })
}

fn read_card(card: &Value) -> Result<(String, String), String> {
    let read = |name: &str| card[name].as_str().map(str::to_owned);
    read("card").zip(read("text")).ok_or_else(|| {
        format!("each card needs card (\"w12\") and text (its translation); got {card}.")
    })
}

/// None when it isn't known: the captions may be older than their transcript.
async fn spoken_language(call: &Call, item: &str) -> Option<String> {
    let desk = Desk::new(Arc::clone(&call.view.project));
    let captions = desk.find(item)?.item;
    if captions.language.is_some() {
        return captions.language.clone();
    }
    let analyzer = call.caller.hosts().analyzer.as_ref()?;
    let edit = Edit {
        folder: call.view.folder.clone(),
        revision: call.view.revision,
        project: call.view.project.clone(),
    };
    match analyzer.speech(edit, captions.source.clone()?).await {
        Ok(Heard::Speech(speech)) => speech.transcript.language.clone(),
        _ => None,
    }
}

impl Work {
    fn new(project: &Arc<Project>, request: &Request) -> Result<Self, String> {
        let desk = Desk::new(Arc::clone(project));
        let items = match &request.item {
            Some(item) => vec![item.clone()],
            None => desk.captions_to_translate(),
        };
        let mut first = None;
        for item in items {
            let work = Self::on(&desk, item, request)?;
            if work.left > 0 {
                return Ok(work);
            }
            first.get_or_insert(work);
        }
        first.ok_or_else(|| NO_CAPTIONS.to_string())
    }

    fn on(desk: &Desk, item: Id, request: &Request) -> Result<Self, String> {
        let cards = desk.translation_cards(&item, request.language)?;
        let only = request.only.as_deref();
        let is_asked = |card: &&TranslationCard| match only {
            Some(only) => only.contains(&card.id),
            None => card.is_open(),
        };
        let part: Vec<_> = cards.iter().filter(is_asked).take(PART).cloned().collect();
        Ok(Self {
            left: cards.iter().filter(|card| card.is_open()).count(),
            part,
            cards,
            item,
        })
    }

    /// Why these texts aren't those of the part.
    fn problem(&self, request: &Request) -> Option<String> {
        let sent: HashSet<_> = request
            .texts
            .iter()
            .map(|(card, _)| card.as_str())
            .collect();
        let is_known = |id: &&str| self.cards.iter().any(|card| card.id == *id);
        let extra = request.texts.iter().map(|(card, _)| card.as_str());
        let extra: Vec<_> = extra.filter(|id| !is_known(id)).collect();
        if !extra.is_empty() {
            return Some(format!(
                "{} has no card {} (now): nothing was put in. The cards to translate are below.",
                self.item,
                first_few(&extra, MOST_NAMED)
            ));
        }
        let is_revision = !self
            .cards
            .iter()
            .any(|card| card.is_open() && sent.contains(&*card.id));
        let missing = self.part.iter().map(|card| card.id.as_str());
        let missing: Vec<_> = missing.filter(|id| !sent.contains(id)).collect();
        if missing.is_empty() || (is_revision && request.only.is_none()) {
            return None;
        }
        Some(format!(
            "Cards of this part are missing: {}. Nothing was put in: send the whole part, or name the cards you want in only.",
            first_few(&missing, MOST_NAMED)
        ))
    }

    fn answer(&self, request: &Request, spoken: Option<&str>) -> Value {
        let mut answer = json!({ "item": self.item, "language": request.language });
        if let Some(spoken) = spoken {
            answer["spoken"] = spoken.into();
        }
        answer["left"] = self.left.into();
        answer["cards"] = self.part.iter().map(card_value).collect();
        answer["note"] = if self.part.is_empty() { DONE } else { HOW }.into();
        answer
    }
}

fn card_value(card: &TranslationCard) -> Value {
    let mut value = json!({
        "card": card.id,
        "from": card.from.round() as i64,
        "to": card.to.round() as i64,
        "text": card.original,
        "room": card.room,
    });
    if card.state == TranslationState::Changed {
        value["changed"] = true.into();
    }
    if !card.text.is_empty() {
        value["translation"] = card.text.as_str().into();
    }
    value
}

fn put_in(
    session: &mut EditingSession,
    by: &Editor,
    request: &Request,
    spoken: Option<&str>,
) -> Edited {
    let work = match Work::new(session.project(), request) {
        Ok(work) => work,
        Err(problem) => return Edited::refused(problem),
    };
    if let Some(problem) = work.problem(request).filter(|_| !request.texts.is_empty()) {
        let mut answer = work.answer(request, spoken);
        answer["refused"] = problem.into();
        return ToolAnswer::refused_with(&answer).into();
    }
    let plan = match planned(session.project(), &work.item, request, spoken) {
        Ok(plan) => plan,
        Err(problem) => return Edited::refused(problem),
    };
    let mut edit = None;
    if !plan.ops.is_empty() {
        let after = match by.make(session, &plan.ops, &plan.summary) {
            Ok(after) => after,
            Err(error) => return by.refusal(session, &error, REFUSED),
        };
        edit = Some(TurnEdit {
            revision: after.revision,
            lines: vec![format!("{} ({})", plan.summary, work.item)],
            summary: plan.summary,
            at: None,
            media: None,
        });
    }
    let next = Request {
        texts: Vec::new(),
        only: None,
        item: request.item.clone(),
        ..*request
    };
    let mut answer = match Work::new(session.project(), &next) {
        Ok(next_part) => next_part.answer(&next, spoken),
        Err(problem) => return Edited::refused(problem),
    };
    answer["translated"] = request.texts.len().into();
    add_too_long(&mut answer, session.project(), &work.item, request);
    answer["revision"] = session.revision().into();
    let others = by.others(session);
    others.add_to(&mut answer);
    Edited {
        answer: ToolAnswer::value(&answer),
        given: others.given,
        edit,
        added_tracks: Vec::new(),
    }
}

/// The texts, and the language in its place once nothing is left to translate.
fn planned(
    project: &Arc<Project>,
    item: &str,
    request: &Request,
    spoken: Option<&str>,
) -> Result<Plan, String> {
    let desk = Desk::new(Arc::clone(project));
    let mut plan = match request.texts.is_empty() {
        true => Plan::default(),
        false => desk.translate_captions(item, request.language, spoken, &request.texts)?,
    };
    let Some(place) = request.place else {
        return Ok(plan);
    };
    let items = match &request.item {
        Some(item) => vec![item.clone()],
        None => desk.captions_to_translate(),
    };
    for item in items {
        let after = Desk::new(desk.draft(&plan.ops).map_err(|error| error.to_string())?);
        let cards = after.translation_cards(&item, request.language)?;
        if cards.is_empty() || cards.iter().any(TranslationCard::is_open) {
            continue;
        }
        let shown = after.place_language(&item, request.language, place)?;
        if plan.summary.is_empty() {
            plan.summary = shown.summary;
        }
        plan.ops.extend(shown.ops);
    }
    Ok(plan)
}

fn add_too_long(answer: &mut Value, project: &Arc<Project>, item: &str, request: &Request) {
    let desk = Desk::new(Arc::clone(project));
    let cards = desk
        .translation_cards(item, request.language)
        .unwrap_or_default();
    let is_sent = |card: &TranslationCard| request.texts.iter().any(|(id, _)| *id == card.id);
    let long = cards
        .iter()
        .filter(|card| is_sent(card) && card.letters() > card.room);
    let long: Vec<_> = long
        .map(|card| json!({ "card": card.id, "letters": card.letters(), "room": card.room }))
        .collect();
    if !long.is_empty() {
        answer["tooLong"] = long.into();
        answer["tooLongNote"] = TOO_LONG.into();
    }
}
