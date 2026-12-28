//! `captions_make`: captions of what a media says.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_core::captions::{CaptionsRequest, Cards, MadeCaptions};
use uncut_core::plan::Desk;
use uncut_core::text::name_shipped_fonts;
use uncut_core::transcript::Speech;
use uncut_model::CaptionMode;
use uncut_protocol::agent::TurnEdit;
use uncut_store::EditingSession;

use super::arguments::{check_flag, given};
use super::made::{Edited, Editor};
use super::outline::MOST_CARDS;
use super::spoken::{self, media_in, sound_media};
use super::{Arguments, Call, ToolAnswer};

const MODES: [&str; 3] = ["line", "word", "single"];
const AGAIN: &str = "Call captions_make again with the same arguments (it joins the running job).";
const REFUSED: &str =
    "No captions were made. Call captions_make again (it plans on the newest project).";
const FIXES_NOTE: &str = "The transcript changed since the captions were made, so their word fixes and forced card starts were dropped: redo them with edit_captions.";
const ANY_TRACK: &str =
    "every item that plays the media, on any track (it isn't heard through the main track)";

pub async fn make(call: Call) -> ToolAnswer {
    let request = match read(&call) {
        Ok(request) => request,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let speech = match spoken::hear(&call, &request.media, "to caption", AGAIN).await {
        Ok(speech) => speech,
        Err(answer) => return answer,
    };
    let make =
        move |session: &mut EditingSession, by: &Editor| make_on(session, by, &request, &speech);
    call.caller.edit(Box::new(make)).await
}

fn read(call: &Call) -> Result<CaptionsRequest, String> {
    let desk = Desk::new(Arc::clone(&call.view.project));
    let spoken = spoken::asked(&desk, &call.arguments)?;
    sound_media(&call.view.project, &spoken.media, "to caption")?;
    wishes(CaptionsRequest::new(spoken.media), &call.arguments)
}

fn wishes(mut request: CaptionsRequest, arguments: &Arguments) -> Result<CaptionsRequest, String> {
    if let Some(mode) = given(arguments, "mode") {
        let mode = mode.as_str().filter(|mode| MODES.contains(mode));
        let mode = mode.ok_or("mode must be \"line\", \"word\" or \"single\".")?;
        request.mode = Some(mode.to_string());
    }
    if let Some(look) = given(arguments, "look") {
        let look = look.as_str();
        let look = look.ok_or("look must be a text-style module id, e.g. text.caption.")?;
        request.look = Some(look.to_string());
    }
    if let Some(lines) = given(arguments, "lines") {
        if !lines.is_object() {
            return Err(
                "lines must be an object (maxChars, maxLines, maxSeconds, maxWords, pause).".into(),
            );
        }
        request.lines = Some(lines.clone());
    }
    check_flag(arguments, "hideFillers")?;
    request.hide_fillers = arguments.get("hideFillers").and_then(Value::as_bool);
    Ok(request)
}

fn make_on(
    session: &mut EditingSession,
    by: &Editor,
    request: &CaptionsRequest,
    speech: &Speech,
) -> Edited {
    let desk = Desk::new(Arc::clone(session.project()));
    let mut made = match desk.make_captions(speech, request) {
        Ok(made) => made,
        Err(problem) => return Edited::refused(problem),
    };
    name_shipped_fonts(desk.project(), &mut made.plan.ops);
    let after = match by.make(session, &made.plan.ops, &made.plan.summary) {
        Ok(after) => after,
        Err(error) => return by.refusal(session, &error, REFUSED),
    };
    let project = after.project;
    let items = project.tracks.iter().flat_map(|track| &track.items);
    let mut items = items.filter(|item| item.id == made.item);
    let Some(item) = items.next() else {
        return Edited::refused("The captions were made but aren't in the project any more.");
    };
    let cards = Cards::new(&project, item).list();
    let mode = item.mode.unwrap_or(CaptionMode::Line);
    let is_on_any_track = item.any_track == Some(true);
    let mut answer = json!({
        "media": request.media,
        "item": made.item,
        "remade": made.is_remade,
    });
    if made.fixes_dropped > 0 {
        answer["fixesDropped"] = made.fixes_dropped.into();
        answer["fixesNote"] = FIXES_NOTE.into();
    }
    answer["mode"] = mode.as_str().into();
    answer["words"] = made.words.into();
    answer["cardCount"] = cards.len().into();
    let shown = cards.iter().take(MOST_CARDS).map(|card| card.to_value());
    answer["cards"] = shown.collect();
    answer["revision"] = after.revision.into();
    if is_on_any_track {
        answer["follows"] = ANY_TRACK.into();
    }
    if cards.is_empty() {
        let place = match is_on_any_track {
            true => "timeline",
            false => "main track",
        };
        let note = format!("No speech of this media plays on the {place} yet, so no card shows.");
        answer["notes"] = json!([note]);
    }
    answer["note"] = format!(
        "One edit on your turn (Undo turn reverts it). Frames are the edit's. Fix words with timeline_edit {{\"op\":\"edit_captions\",\"item\":\"{}\",\"words\":[{{\"word\":\"w12\",\"text\":\"…\"}}]}}; look at a card with render_frames.",
        made.item
    )
    .into();
    let others = by.others(session);
    others.add_to(&mut answer);
    let name = media_in(&project, &request.media).map_or("", |media| &media.name);
    let line = line_of(&made, mode, name, cards.len());
    Edited {
        answer: ToolAnswer::value(&answer),
        given: others.given,
        edit: Some(TurnEdit {
            revision: after.revision,
            summary: made.plan.summary,
            lines: vec![line],
            at: None,
            media: None,
        }),
        added_tracks: Vec::new(),
    }
}

fn line_of(made: &MadeCaptions, mode: CaptionMode, name: &str, cards: usize) -> String {
    let verb = if made.is_remade { "Remade" } else { "Made" };
    let kind = match mode {
        CaptionMode::Word => "word-by-word ",
        CaptionMode::Single => "one-word ",
        CaptionMode::Line => "",
    };
    let plural = if cards == 1 { "" } else { "s" };
    let dropped = match made.fixes_dropped {
        0 => String::new(),
        1 => "; 1 fix dropped (the transcript changed)".to_string(),
        count => format!("; {count} fixes dropped (the transcript changed)"),
    };
    let (words, item) = (made.words, &made.item);
    format!(
        "{verb} {kind}captions of {name} ({cards} card{plural}, {words} words) as {item}{dropped}"
    )
}
