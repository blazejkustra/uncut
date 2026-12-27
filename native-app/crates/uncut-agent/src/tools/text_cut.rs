//! `transcript_edit`: words, pauses and fillers cut out of the timeline.

use std::sync::{Arc, LazyLock};

use serde_json::{Value, json};
use uncut_compat::json::{number, stringify};
use uncut_compat::number::to_fixed;
use uncut_compat::pattern::Regex;
use uncut_compat::text::utf16_len;
use uncut_core::plan::{Desk, retime_notes, with_graphic_retime};
use uncut_core::transcript::{CutText, CutWords, Speech, TextCut, TextCutRequest, USUAL_PAUSE};
use uncut_protocol::agent::TurnEdit;
use uncut_store::EditingSession;

use super::arguments::{check_flag, count, given, is_on};
use super::made::{Edited, Editor};
use super::outline::{end_of, seconds};
use super::spoken::{self, Spoken, elsewhere, of_item, sound_media};
use super::{Arguments, Call, ToolAnswer};
use crate::js::{head, pattern};

static WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^w?\d+$"));

const DRY: &str = "A dry run: nothing changed. duration is what the edit would be; call again without dryRun to cut.";
const NOTHING: &str = "Nothing to cut, so nothing changed.";
const DONE: &str = "One edit on your turn (Undo turn reverts it). Word ids don't change (they belong to the media's transcript): transcript_read still lists every word of the file, including the ones now cut; project_read shows the clips that are left.";
const REFUSED: &str = "Nothing was cut. transcript_edit plans on the newest project each time, so call it again with the same arguments (the user's changes stay).";
const AGAIN: &str = "Call transcript_edit again with the same arguments (it joins the running job), or transcript_read to follow it.";

struct Cut {
    spoken: Spoken,
    request: TextCutRequest,
    is_dry_run: bool,
    speech: Box<Speech>,
}

pub async fn edit(call: Call) -> ToolAnswer {
    let asked = read(&call);
    let (spoken, request) = match asked {
        Ok(asked) => asked,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let speech = match spoken::hear(&call, &spoken.media, "to cut by text", AGAIN).await {
        Ok(speech) => speech,
        Err(answer) => return answer,
    };
    let cut = Cut {
        spoken,
        request,
        is_dry_run: is_on(&call.arguments, "dryRun"),
        speech,
    };
    call.caller
        .edit(Box::new(move |session, by| cut.make(session, by)))
        .await
}

fn read(call: &Call) -> Result<(Spoken, TextCutRequest), String> {
    let desk = Desk::new(Arc::clone(&call.view.project));
    let spoken = spoken::asked(&desk, &call.arguments)?;
    sound_media(&call.view.project, &spoken.media, "to cut")?;
    Ok((spoken, request_of(&call.arguments)?))
}

fn request_of(arguments: &Arguments) -> Result<TextCutRequest, String> {
    let mut request = TextCutRequest::default();
    if let Some(remove) = given(arguments, "remove") {
        let list = remove.as_array().filter(|list| !list.is_empty());
        let list = list.ok_or(
            "remove must be a list of word ranges like {\"from\":\"w12\",\"to\":\"w20\"} (word ids from transcript_read).",
        )?;
        let words = list.iter().map(words_of);
        request.words = words.collect::<Result<_, _>>()?;
    }
    if let Some(pauses) = given(arguments, "pauses") {
        request.pauses = Some(least_pause(pauses).ok_or_else(|| {
            let usual = uncut_compat::number::to_text(USUAL_PAUSE);
            format!("pauses must be {{\"min\": seconds}} (0.1 to 60; {usual} if left out).")
        })?);
    }
    check_flag(arguments, "fillers")?;
    request.fillers = is_on(arguments, "fillers");
    check_flag(arguments, "dryRun")?;
    if request.words.is_empty() && request.pauses.is_none() && !request.fillers {
        return Err(
            "Say what to cut: remove (word ranges), pauses ({min} seconds) and/or fillers: true."
                .into(),
        );
    }
    Ok(request)
}

fn words_of(range: &Value) -> Result<CutWords, String> {
    let from = range.get("from").and_then(word);
    let to = match range.get("to") {
        None => from,
        Some(to) => word(to),
    };
    let (Some(from), Some(to)) = (from, to) else {
        return Err(format!(
            "Each remove entry needs from (and optionally to) as word ids like \"w12\" from transcript_read; got {}.",
            stringify(range)
        ));
    };
    Ok(CutWords {
        from,
        to,
        clip: None,
    })
}

fn word(value: &Value) -> Option<f64> {
    if let Some(text) = value.as_str().filter(|text| WORD.is_match(text)) {
        return text.trim_start_matches('w').parse().ok();
    }
    count(value).map(|index| index as f64)
}

fn least_pause(pauses: &Value) -> Option<f64> {
    let least = match pauses {
        Value::Bool(true) => USUAL_PAUSE,
        Value::Array(_) => USUAL_PAUSE,
        Value::Object(fields) => match fields.get("min") {
            None | Some(Value::Null) => USUAL_PAUSE,
            Some(least) => least.as_f64()?,
        },
        _ => return None,
    };
    (0.1..=60.0).contains(&least).then_some(least)
}

impl Cut {
    /// Plans on the project as it is after the wait for the words.
    fn make(self, session: &mut EditingSession, by: &Editor) -> Edited {
        let project = Arc::clone(session.project());
        let media = &self.spoken.media;
        if !project.media.iter().any(|other| other.id == *media) {
            return Edited::refused(format!("{media} isn't in the project any more."));
        }
        let desk = Desk::new(Arc::clone(&project));
        let plan = self.plan(&desk);
        let plan = match plan {
            Ok(plan) => plan,
            Err(problem) => return Edited::refused(problem),
        };
        let fps = project.canvas.fps;
        let mut answer = self.told(&plan, fps);
        if self.is_dry_run || plan.plan.ops.is_empty() {
            answer["applied"] = false.into();
            answer["revision"] = session.revision().into();
            answer["duration"] = number(plan.after);
            answer["seconds"] = seconds(plan.after, fps);
            answer["durationBefore"] = number(plan.before);
            answer["note"] = if self.is_dry_run { DRY } else { NOTHING }.into();
            return ToolAnswer::value(&answer).into();
        }
        let retimed = with_graphic_retime(&project, plan.plan.ops.clone());
        let after = match by.make(session, &retimed.ops, &plan.plan.summary) {
            Ok(after) => after,
            Err(error) => return by.refusal(session, &error, REFUSED),
        };
        let others = by.others(session);
        let end = end_of(&after.project);
        answer["applied"] = true.into();
        answer["revision"] = after.revision.into();
        answer["duration"] = number(end);
        answer["seconds"] = seconds(end, fps);
        answer["durationBefore"] = number(plan.before);
        if !retimed.graphics.is_empty() {
            answer["graphicsRetimed"] = retime_notes(&retimed.graphics, fps).into();
        }
        answer["note"] = DONE.into();
        others.add_to(&mut answer);
        Edited {
            answer: ToolAnswer::value(&answer),
            given: others.given,
            edit: Some(TurnEdit {
                revision: after.revision,
                summary: plan.plan.summary,
                lines: plan.cuts.iter().map(|cut| line_of(cut, fps)).collect(),
                at: None,
                media: None,
            }),
            added_tracks: Vec::new(),
        }
    }

    /// An item that an earlier cut split is cut in all its pieces.
    fn plan(&self, desk: &Desk) -> Result<CutText, String> {
        let mut request = self.request.clone();
        match &self.spoken.item {
            Some(item) => {
                let followed = of_item(desk, item)?.followed;
                (request.clips, request.items) = (followed.clips, followed.items);
            }
            None => request.items = elsewhere(desk, &self.spoken.media),
        }
        desk.cut_text(&self.spoken.media, &self.speech, &request)
    }

    fn told(&self, plan: &CutText, fps: f64) -> Value {
        let mut told = json!({ "media": self.spoken.media });
        if let Some(item) = &self.spoken.item {
            told["item"] = item.as_str().into();
        }
        let cuts = plan.cuts.iter().map(|cut| told_cut(cut, fps));
        told["removed"] = cuts.collect();
        told["framesRemoved"] = number(plan.removed);
        told["secondsSaved"] = seconds(plan.removed, fps);
        if !plan.notes.is_empty() {
            told["notes"] = plan.notes.clone().into();
        }
        told
    }
}

fn told_cut(cut: &TextCut, fps: f64) -> Value {
    let mut told = json!({});
    match cut.words {
        Some((first, last)) if first == last => told["words"] = format!("w{first}").into(),
        Some((first, last)) => told["words"] = format!("w{first}–w{last}").into(),
        None => {}
    }
    told["text"] = match cut.text.as_str() {
        "" => "(pause)",
        text => text,
    }
    .into();
    for (key, count) in [("pauses", cut.pauses), ("fillers", cut.fillers)] {
        if count > 0 {
            told[key] = count.into();
        }
    }
    told["mediaFrames"] = json!({ "start": number(cut.from), "end": number(cut.to) });
    told["frames"] = number(cut.frames);
    told["seconds"] = seconds(cut.frames, fps);
    told["clips"] = cut.clips.clone().into();
    told
}

/// "Cut "so yeah" (1.2 s) from clip-1"
fn line_of(cut: &TextCut, fps: f64) -> String {
    let pauses = match cut.pauses {
        1 => "a pause".to_string(),
        count => format!("{count} pauses"),
    };
    let text = match utf16_len(&cut.text) > 50 {
        true => head(&cut.text, 49) + "…",
        false => cut.text.clone(),
    };
    let (what, in_all) = match (cut.text.is_empty(), cut.pauses) {
        (true, _) => (format!("Removed {pauses}"), ""),
        (false, 0) => (format!("Cut \"{text}\""), ""),
        (false, _) => (format!("Cut \"{text}\" and {pauses}"), " in all"),
    };
    let length = to_fixed(cut.frames / fps, 1);
    format!("{what} ({length} s{in_all}) from {}", cut.clips.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(arguments: Value) -> Result<TextCutRequest, String> {
        request_of(arguments.as_object().unwrap())
    }

    #[test]
    fn words_are_named_by_number_or_id() {
        let request = read(json!({ "remove": [{ "from": "w3", "to": 5 }, { "from": "7" }] }));
        let words = request.unwrap().words;
        let ends: Vec<_> = words.iter().map(|words| (words.from, words.to)).collect();
        assert_eq!(ends, [(3.0, 5.0), (7.0, 7.0)]);
        for wrong in [
            json!([]),
            json!("w3"),
            json!([{ "to": "w3" }]),
            json!([{ "from": "x3" }]),
        ] {
            assert!(read(json!({ "remove": wrong })).is_err());
        }
    }

    #[test]
    fn a_pause_is_a_tenth_of_a_second_to_a_minute() {
        assert_eq!(
            read(json!({ "pauses": true })).unwrap().pauses,
            Some(USUAL_PAUSE)
        );
        assert_eq!(
            read(json!({ "pauses": { "min": 2 } })).unwrap().pauses,
            Some(2.0)
        );
        for wrong in [
            json!(false),
            json!({ "min": 0.05 }),
            json!({ "min": 61 }),
            json!(1),
        ] {
            assert!(read(json!({ "pauses": wrong })).is_err());
        }
        assert!(read(json!({ "fillers": false })).is_err());
    }
}
