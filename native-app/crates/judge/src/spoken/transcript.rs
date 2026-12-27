use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_core::Envelope;
use uncut_core::plan::Planned;
use uncut_core::transcript::{
    CaptionsAsked, CutWords, FillerKind, HeardWord, HeardWords, Pause, PauseEdge, TextCut,
    TextCutRequest, TranscriptCut, TranscriptScope, fillers_of, head_frames, pauses_of,
    tail_frames,
};
use uncut_model::JsonField;
use uncut_model::patch::Patch;

use super::{show, talk};
use crate::plans::{self, Gesture, Planner};

pub const ANSWERS: &[(&str, Planner)] = &[
    ("transcript.heard", heard),
    ("transcript.fillers", fillers),
    ("transcript.pauses", pauses),
    ("transcript.margins", |g| {
        let rates = plans::numbers(g.input, "fps")?.into_iter();
        Ok(rates
            .map(|fps| json!([number(head_frames(fps)), number(tail_frames(fps))]))
            .collect())
    }),
    ("transcript.envelope", |g| {
        let envelope = Envelope::from_stored(&g.input["stored"]);
        Ok(envelope.map_or(Value::Null, |envelope| {
            let levels = envelope.db.iter().map(|level| number(f64::from(*level)));
            json!({
                "rate": number(envelope.rate),
                "db": levels.collect::<Value>(),
                "stored": envelope.to_stored(),
            })
        }))
    }),
    ("transcript.cut", cut),
    ("transcript.words", words),
    ("transcript.cutWords", cut_words),
    ("transcript.removePauses", |g| {
        let scope = talk::scope(g);
        let least = g.number("min")?;
        let removed = g
            .desk
            .remove_pauses(&talk::transcribed(g)?, least, scope.as_ref());
        show_cut(g, removed)
    }),
    ("transcript.removeFillers", |g| {
        let scope = talk::scope(g);
        let removed = g
            .desk
            .remove_fillers(&talk::transcribed(g)?, scope.as_ref());
        show_cut(g, removed)
    }),
    ("transcript.makeCaptions", |g| {
        let asked = CaptionsAsked {
            mode: g.read("mode")?,
            look: g.text("look")?.to_owned(),
            style: g.some_text("captionStyle").map(str::to_owned),
        };
        let scope = talk::scope(g);
        let made = g
            .desk
            .make_all_captions(&talk::transcribed(g)?, &asked, scope.as_ref());
        show(g, made, |made| {
            let fields = json!({ "items": [made.item], "remade": made.is_remade });
            (made.plan, fields)
        })
    }),
];

fn heard(g: &Gesture) -> Result<Value> {
    let heard = talk::asked(g)?.heard();
    Ok(json!({
        "words": heard.words.iter().map(talk::word).collect::<Value>(),
        "endMeasured": heard.is_end_measured,
        "startMeasured": heard.is_start_measured,
    }))
}

fn fillers(g: &Gesture) -> Result<Value> {
    let transcript = talk::asked(g)?.transcript;
    let fillers = fillers_of(&transcript.words, transcript.language.as_deref());
    let described = fillers.iter().map(|filler| {
        let kind = match filler.kind {
            FillerKind::Hesitation => "hesitation",
            FillerKind::Maybe => "maybe",
        };
        json!({ "i": filler.index, "n": filler.words, "kind": kind })
    });
    Ok(described.collect())
}

fn pauses(g: &Gesture) -> Result<Value> {
    let speech = talk::asked(g)?;
    let pauses = pauses_of(&speech.transcript.words, &speech.sounds(), g.number("min")?);
    Ok(pauses.iter().map(describe_pause).collect())
}

fn describe_pause(pause: &Pause) -> Value {
    let mut fields = json!({
        "start": number(pause.start),
        "end": number(pause.end),
        "after": pause.after.map_or(-1, |index| index as i64),
    });
    if let Some(edge) = &pause.edge {
        fields["edge"] = match edge {
            PauseEdge::Start => "start".into(),
            PauseEdge::End => "end".into(),
        };
    }
    if let Some(is_silent) = pause.is_silent {
        fields["silent"] = is_silent.into();
    }
    fields
}

fn cut(g: &Gesture) -> Result<Value> {
    let request = cut_request(&g.input["request"])?;
    let cut = g
        .desk
        .cut_text(g.text("media")?, &talk::asked(g)?, &request);
    let before = g.desk.project().to_value();
    show(g, cut, |cut| {
        let patch = Patch::between(&before, &cut.project.to_value()).to_value();
        let fields = json!({
            "cuts": cut.cuts.iter().map(describe_cut).collect::<Value>(),
            "framesRemoved": number(cut.removed),
            "before": number(cut.before),
            "after": number(cut.after),
            "notes": cut.notes,
            "project": patch,
        });
        (cut.plan, fields)
    })
}

fn cut_request(request: &Value) -> Result<TextCutRequest> {
    let list = |key: &str| {
        let list = request.get(key);
        list.map(|_| plans::ids(request, key)).transpose()
    };
    let ranges = request["remove"].as_array().into_iter().flatten();
    let ranges = ranges.map(|range| {
        Ok(CutWords {
            from: plans::number(range, "from")?,
            to: plans::number(range, "to")?,
            clip: range["clip"].as_str().map(str::to_owned),
        })
    });
    Ok(TextCutRequest {
        words: ranges.collect::<Result<_>>()?,
        pauses: request["pauses"]["min"].as_f64(),
        fillers: request["fillers"] == true,
        clips: list("clips")?,
        items: list("items")?,
        by_hand: false,
    })
}

fn describe_cut(cut: &TextCut) -> Value {
    let mut fields = json!({
        "from": number(cut.from),
        "to": number(cut.to),
        "text": cut.text,
        "pauses": cut.pauses,
        "fillers": cut.fillers,
        "frames": number(cut.frames),
        "clips": cut.clips,
    });
    if let Some((first, last)) = cut.words {
        fields["words"] = json!([first, last]);
    }
    fields
}

fn words(g: &Gesture) -> Result<Value> {
    let scope = talk::scope(g);
    let heard = HeardWords::new(&talk::transcribed(g)?);
    let words = heard.on_timeline(g.desk.project(), scope.as_ref());
    let choices = g.desk.source_choices();
    let sources = choices.iter().map(|choice| {
        json!({
            "id": choice.item,
            "label": choice.label,
            "scope": describe_scope(&choice.scope),
        })
    });
    let tracks = g.desk.project().tracks.iter();
    let speakers = tracks
        .flat_map(|track| &track.items)
        .map(|item| g.desk.speech_item(item).map(|item| item.id.as_str()));
    Ok(json!({
        "words": words.iter().map(describe_word).collect::<Value>(),
        "scope": scope.as_ref().map_or(Value::Null, describe_scope),
        "media": g.desk.media_on_main(),
        "sources": sources.collect::<Value>(),
        "speakers": speakers.collect::<Vec<_>>(),
    }))
}

fn describe_scope(scope: &TranscriptScope) -> Value {
    json!({ "media": scope.media, "items": scope.items, "anchor": scope.anchor })
}

fn describe_word(word: &HeardWord) -> Value {
    let mut fields = Map::new();
    fields.insert("clip".to_owned(), word.clip.into());
    fields.insert("media".to_owned(), word.media.into());
    fields.insert("index".to_owned(), word.index.into());
    fields.insert("start".to_owned(), number(word.from));
    fields.insert("end".to_owned(), number(word.to));
    if let Some(via) = word.via {
        fields.insert("via".to_owned(), via.into());
    }
    fields.into()
}

fn cut_words(g: &Gesture) -> Result<Value> {
    let scope = talk::scope(g);
    let transcribed = talk::transcribed(g)?;
    let heard = HeardWords::new(&transcribed);
    let words = heard.on_timeline(g.desk.project(), scope.as_ref());
    let last = g.index("to")?.min(words.len());
    let first = g.index("from")?.min(last);
    let picked = words.get(first..last).context("the picked words")?;
    show_cut(g, g.desk.cut_words(&transcribed, picked, scope.as_ref()))
}

fn show_cut(g: &Gesture, cut: Planned<TranscriptCut>) -> Result<Value> {
    show(g, cut, |cut| {
        let fields = json!({
            "framesRemoved": number(cut.removed),
            "words": cut.words,
            "pauses": cut.pauses,
            "fillers": cut.fillers,
            "notes": cut.notes,
        });
        (cut.plan, fields)
    })
}
