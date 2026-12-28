//! `screen_record`: the user allows it on a card, the window records.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use uncut_model::Project;
use uncut_protocol::agent::{ScreenAsk, ScreenTake, TurnEdit};
use uncut_protocol::{SavedPart, TakeKind};

use super::modules::NOT_HERE;
use super::{Arguments, Call, ToolAnswer, arguments};
use crate::hosts::{ScreenWanted, TakeAdded, TakeMade, Workshop};
use crate::js::head;
use crate::team::{Asks, Patience, ToolCaller, Verdict};

const LONGEST: f64 = 300.0;
/// For asking macOS, counting down and saving the file.
const AROUND_A_TAKE: f64 = 123.0;
const LONGEST_SOURCE: usize = 200;
const LONGEST_NAME: usize = 120;

/// For an agent that works without a window, in place of the usual words.
pub(super) const WITHOUT_WINDOW: &str = "Record the user's screen or a window (a browser window shows as its page title) on this Mac for some seconds, as media of the project. It works only when the user allowed it in the command of this server (--allow screen), and then it records at once, without another question: tell the user what you are about to record before you call it. In a project that is open in Uncut the user is asked on a card there instead, whatever the command allows. The result gives the media id and the source's name.";

pub async fn record(call: Call) -> ToolAnswer {
    let Some(asked) = asked_of(&call.arguments) else {
        return ToolAnswer::refused("seconds must be more than 0 and at most 300.");
    };
    let Some(workshop) = &call.caller.hosts().workshop else {
        return ToolAnswer::refused(NOT_HERE);
    };
    if !call.caller.has_window() && !workshop.records_screen() {
        return ToolAnswer::refused(
            "Uncut can't record the screen of this computer without its window. Ask the user for a recording.",
        );
    }
    let longest = Duration::from_secs_f64(asked.seconds + AROUND_A_TAKE);
    let text = text_of(&asked);
    let asks = Asks::Screen;
    let wanted = ScreenWanted {
        project: call.view.folder.clone(),
        fps: call.view.project.canvas.fps,
        asked: asked.clone(),
        work: call.caller.work().clone(),
    };
    let answer = call.caller.ask(asks, &text, Patience::Approval, |card| {
        card.screen = Some(asked);
    });
    let answer = match answer.await {
        Ok(answer) => answer,
        Err(why) => return ToolAnswer::refused_with(&not_approved(&why)),
    };
    if let Some(refusal) = refusal_of(answer.verdict) {
        return ToolAnswer::refused_with(&refusal);
    }
    let nothing = |why: &str| ToolAnswer::refused(format!("Nothing was recorded: {why}"));
    let taken = match call.caller.has_window() {
        true => call.caller.take(answer, longest).await.and_then(file_of),
        false => {
            let recorded = workshop.record_screen(wanted).await;
            let recorded = recorded.map(|(path, source)| (path, Some(source)));
            recorded.map_err(|refusal| refusal.message)
        }
    };
    let (path, source) = match taken {
        Ok(taken) => taken,
        Err(why) => return nothing(&why),
    };
    let source = source
        .as_deref()
        .map(|name| head(name.trim(), LONGEST_NAME));
    let source = source.filter(|name| !name.is_empty());
    let made = TakeMade {
        path,
        source: source.clone(),
        opening: call.view.opening,
        turn: call.caller.turn().to_string(),
    };
    let (caller, workshop) = (call.caller.clone(), Arc::clone(workshop));
    let adding = async move { add(&caller, &*workshop, made).await };
    let added = match call.caller.to_the_end(adding).await {
        Some(Ok(added)) => added,
        Some(Err(why)) => {
            return ToolAnswer::refused(format!("The recording wasn't added: {why}"));
        }
        None => return ToolAnswer::refused("Uncut is closing."),
    };
    let view = call.caller.view().await;
    let mut answer = answer_of(&added, view.as_ref().map(|view| &*view.project));
    if let Some(source) = source {
        answer["source"] = source.into();
    }
    ToolAnswer::value(&answer)
}

async fn add(
    caller: &ToolCaller,
    workshop: &dyn Workshop,
    made: TakeMade,
) -> Result<TakeAdded, String> {
    let added = workshop.add_take(made).await;
    let added = added.map_err(|refusal| refusal.message)?;
    if let Some(revision) = added.revision {
        let summary = format!("Recorded {}", added.saved.name);
        let media = added.saved.media.iter().map(|part| part.media_id.clone());
        let edit = TurnEdit {
            revision,
            lines: vec![summary.clone()],
            summary,
            at: None,
            media: Some(media.collect()),
        };
        caller.note_edit(edit, true).await;
    }
    Ok(added)
}

fn file_of(take: ScreenTake) -> Result<(PathBuf, Option<String>), String> {
    match (take.path, take.problem) {
        (_, Some(problem)) => Err(problem),
        (Some(path), None) => Ok((path.into(), take.source)),
        (None, None) => Err("no file came back".to_string()),
    }
}

fn answer_of(added: &TakeAdded, project: Option<&Project>) -> Value {
    let saved = &added.saved;
    let part = |kind| saved.media.iter().find(|part| part.kind == kind);
    let row =
        |part: &SavedPart| json!({ "id": part.media_id, "name": part.name, "path": part.file });
    let mut answer = part(TakeKind::Screen).map(row).unwrap_or_default();
    answer["seconds"] = saved.seconds.into();
    let probe = project.and_then(|project| {
        let media = project.media.iter().find(|media| answer["id"] == *media.id);
        media?.probe.as_ref()
    });
    if let Some(probe) = probe {
        answer["frames"] = json!(probe.frames);
        answer["width"] = json!(probe.width);
        answer["height"] = json!(probe.height);
    }
    answer["revision"] = added.revision.into();
    let mut note = "The recording is in Media (an edit of this turn: Undo turn removes it). Place it with timeline_edit.".to_owned();
    if let Some(microphone) = part(TakeKind::Voiceover) {
        answer["microphone"] = row(microphone);
        note += " The microphone is a media of its own that begins at the same moment and is as long: place both at the same frame.";
    }
    answer["note"] = note.into();
    answer
}

fn asked_of(arguments: &Arguments) -> Option<ScreenAsk> {
    let seconds = arguments.get("seconds")?.as_f64()?;
    let source = arguments::words(arguments, "source");
    (seconds > 0.0 && seconds <= LONGEST).then(|| ScreenAsk {
        source: source.map(|source| head(source, LONGEST_SOURCE)),
        seconds: (seconds * 10.0).round() / 10.0,
        with_mic: arguments::is_on(arguments, "withMic"),
    })
}

fn text_of(asked: &ScreenAsk) -> String {
    let source = asked.source.as_ref().map(|source| format!("\"{source}\""));
    let source = source.as_deref().unwrap_or("your screen");
    let microphone = if asked.with_mic {
        " with the microphone"
    } else {
        ""
    };
    format!("Record {source} for {} s{microphone}", asked.seconds)
}

fn refusal_of(verdict: Verdict) -> Option<Value> {
    let message = match verdict {
        Verdict::Allowed => return None,
        Verdict::Refused => "The user didn't want the screen recorded. Nothing was recorded.",
        Verdict::TimedOut => {
            "Nobody answered the card in the Agent tab within 2 minutes, so nothing was recorded."
        }
        Verdict::Stopped => "The turn was stopped, so nothing was recorded.",
    };
    Some(not_approved(message))
}

fn not_approved(message: &str) -> Value {
    json!({
        "approved": false,
        "message": message,
        "next": "Don't ask again in this turn unless the user asks.",
    })
}
