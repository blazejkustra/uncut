use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_core::captions::{
    CAPTION_STYLES, CaptionStyle, CaptionsEdit, CaptionsRequest, CardBreak, Cards, Highlight,
    ListedCard, WordFix, expand_captions,
};
use uncut_model::{Canvas, JsonField};

use super::{show, talk};
use crate::plans::{self, Gesture, Planner};

pub const ANSWERS: &[(&str, Planner)] = &[
    ("captions.cards", cards),
    ("captions.make", make),
    ("captions.edit", |g| {
        let edited = g
            .desk
            .edit_captions(g.item()?, &caption_edit(&g.input["edit"])?);
        show(g, edited, |plan| (plan, Value::Null))
    }),
    ("captions.style", |g| {
        let styled = g.desk.style_captions(g.item()?, g.text("style")?);
        show(g, styled, |plan| (plan, Value::Null))
    }),
    ("captions.highlight", |g| {
        let highlighted = g
            .desk
            .highlight_captions(g.item()?, &highlight(&g.input["patch"]));
        show(g, highlighted, |plan| (plan, Value::Null))
    }),
    ("captions.agent", |g| {
        let ops = g.input["ops"].as_array().context("ops is a list")?;
        Ok(match expand_captions(g.desk.project(), ops) {
            Ok(ops) => json!({ "ops": ops }),
            Err(problem) => json!({ "problem": problem }),
        })
    }),
    ("captions.styles", |g| {
        let canvas: Canvas = g.read("canvas")?;
        let styles = CAPTION_STYLES.iter();
        Ok(styles.map(|style| describe_style(style, &canvas)).collect())
    }),
];

fn cards(g: &Gesture) -> Result<Value> {
    let Some(spot) = g.desk.find(g.item()?) else {
        return Ok(Value::Null);
    };
    let cards = Cards::new(g.desk.project(), spot.item);
    let extent = cards.extent();
    Ok(json!({
        "list": cards.list().iter().map(ListedCard::to_value).collect::<Value>(),
        "extent": extent.map(|(from, to)| json!({ "from": number(from), "to": number(to) })),
        "coversMain": g.desk.captions_cover_main(spot.item),
    }))
}

fn make(g: &Gesture) -> Result<Value> {
    let text = |key: &str| g.some_text(key).map(str::to_owned);
    let request = CaptionsRequest {
        mode: text("mode"),
        look: text("look"),
        style: text("captionStyle"),
        lines: g.input.get("lines").cloned(),
        hide_fillers: g.input["hideFillers"].as_bool(),
        id: text("id"),
        ..CaptionsRequest::new(g.text("media")?.to_owned())
    };
    let made = g.desk.make_captions(&talk::asked(g)?, &request);
    show(g, made, |made| {
        let fields = json!({
            "itemId": made.item,
            "remade": made.is_remade,
            "words": made.words,
            "fixesDropped": made.fixes_dropped,
        });
        (made.plan, fields)
    })
}

fn caption_edit(edit: &Value) -> Result<CaptionsEdit> {
    let list = |key: &str| edit[key].as_array().into_iter().flatten();
    let words = list("words").map(|word| {
        Ok(WordFix {
            index: plans::number(word, "index")?,
            text: word["text"].as_str().map(str::to_owned),
        })
    });
    let breaks = list("breaks").map(|cut| {
        Ok(CardBreak {
            index: plans::number(cut, "index")?,
            on: cut["on"] == true,
        })
    });
    Ok(CaptionsEdit {
        words: words.collect::<Result<_>>()?,
        breaks: breaks.collect::<Result<_>>()?,
        mode: edit["mode"].as_str().map(str::to_owned),
        lines: edit["lines"].as_object().cloned(),
        hide_fillers: edit["hideFillers"].as_bool(),
        cover: edit["cover"] == true,
    })
}

fn highlight(patch: &Value) -> Highlight {
    let color = |key: &str| {
        let color = patch.get(key)?;
        Some(color.as_str().map(str::to_owned))
    };
    Highlight {
        accent: color("accent"),
        karaoke: patch["karaoke"].as_bool(),
        accent_box: color("accentBox"),
    }
}

fn describe_style(style: &CaptionStyle, canvas: &Canvas) -> Value {
    let mut fields = Map::new();
    fields.insert("id".to_owned(), style.id.into());
    fields.insert("name".to_owned(), style.name.into());
    if let Some(mode) = style.mode {
        fields.insert("mode".to_owned(), mode.to_value());
    }
    fields.insert("fields".to_owned(), style.fields(canvas.height).into());
    if let Some(sample) = style.sample(canvas) {
        fields.insert("sample".to_owned(), sample.to_value());
    }
    fields.into()
}
