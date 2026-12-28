use std::cmp::Reverse;
use std::collections::HashSet;

use indexmap::IndexMap;
use uncut_compat::json::number;
use uncut_compat::number::{round, to_text};
use uncut_core::component::has_words;
use uncut_core::plan::item_name;
use uncut_core::text::{Align, look_of, safe_margin, word_count};
use uncut_model::{Frame, Item, Object};

use super::Findings;
use crate::check::{Finding, Fix};
use crate::context::{Context, ShownText, field, first_of, hold_of, plural, update};
use crate::text::{fillers_in, last_with_and, without_dots, without_periods};

const SMALLEST_SIZE: f64 = 28.0;
const TEXTS_AT_ONCE: usize = 2;

fn finding_on(rule: &str, text: &ShownText, message: String) -> Finding {
    let key = format!("{rule}:{}", text.item.id);
    Finding::new(key, message)
        .item(&text.item.id)
        .at(text.start)
}

fn with_words<'a, 'b>(context: &'b Context<'a>) -> impl Iterator<Item = &'b ShownText<'a>> {
    context.texts.iter().filter(|text| !text.label.is_empty())
}

/// Of the halves of one look only the one that is read for the longest past its hold.
fn one_of_each<'a, 'b>(context: &'b Context<'a>) -> impl Iterator<Item = &'b ShownText<'a>> {
    let lacks = |text: &ShownText| text.frames_to_read(context.fps) - hold_of(text.item);
    with_words(context).filter(move |text| {
        let halves = context.halves(text).filter(|half| !half.label.is_empty());
        let most = halves.reduce(|most, half| {
            if lacks(half) > lacks(most) {
                half
            } else {
                most
            }
        });
        most.is_some_and(|most| most.item.id == text.item.id)
    })
}

pub(crate) fn read_time(context: &Context, findings: &mut Findings) {
    for text in one_of_each(context) {
        let needed = text.frames_to_read(context.fps);
        let hold = hold_of(text.item);
        if hold >= needed {
            continue;
        }
        let words = word_count(text.text());
        let message = format!(
            "\"{}\" is fully on screen for {}, and {words} word{} need about {} to read twice.",
            text.label,
            context.seconds(hold),
            plural(words),
            context.seconds(needed)
        );
        let fix = context.longer(text, needed - hold);
        let finding = finding_on("text-read-time", text, message).over(text.start, text.end());
        findings
            .add(finding.fix_or_hint(fix, "Make it longer (or shorten its moves), or cut words."));
    }
}

pub(crate) fn last_text_hold(context: &Context, findings: &mut Findings) {
    let last = one_of_each(context).max_by(|a, b| a.end().total_cmp(&b.end()));
    let Some(last) = last else {
        return;
    };
    let needed = 3.0 * context.fps;
    if let Some((card, start)) = closing_card(context, last.end()) {
        if let Some(finding) = short_card(context, card, start, needed) {
            findings.add(finding);
        }
        return;
    }
    let hold = hold_of(last.item);
    let is_asked_for_more = last.frames_to_read(context.fps) > needed;
    if hold >= needed || is_asked_for_more {
        return;
    }
    let message = format!(
        "The last text, \"{}\", holds for {}; give the closing line at least 3 s.",
        last.label,
        context.seconds(hold)
    );
    let fix = context.longer(last, needed - hold);
    let finding = finding_on("last-text-hold", last, message).over(last.start, last.end());
    findings.add(finding.fix_or_hint(fix, "Start it earlier or make the video end later."));
}

/// The component with words that is still there when the last text is gone.
fn closing_card<'a>(context: &Context<'a>, texts_end: Frame) -> Option<(&'a Item, Frame)> {
    let shown = context.shown_items();
    let later = shown
        .map(|(_, item, start)| (item, start))
        .filter(|(item, start)| start + item.duration > texts_end && has_words(item));
    later.max_by(|(a, from), (b, to)| (from + a.duration).total_cmp(&(to + b.duration)))
}

fn short_card(context: &Context, card: &Item, start: Frame, needed: Frame) -> Option<Finding> {
    let hold = hold_of(card);
    let message = format!(
        "The last text, \"{}\", holds for {}; give the closing line at least 3 s.",
        item_name(context.project, card),
        context.seconds(hold)
    );
    let finding = Finding::new(format!("last-text-hold:{}", card.id), message)
        .item(&card.id)
        .at(start)
        .over(start, start + card.duration);
    (hold < needed).then(|| finding.hint("Make it longer."))
}

pub(crate) fn late_text(context: &Context, findings: &mut Findings) {
    let closing = 2.0 * context.fps;
    if context.end <= closing {
        return;
    }
    for text in one_of_each(context).filter(|text| text.start > context.end - closing) {
        let message = format!(
            "\"{}\" starts {} before the end, too late to be read.",
            text.label,
            context.seconds(context.end - text.start)
        );
        findings
            .add(finding_on("late-text", text, message).hint("Bring it in earlier, or drop it."));
    }
}

pub(crate) fn trailing_period(context: &Context, findings: &mut Findings) {
    for text in &context.texts {
        let Some(fixed) = without_periods(text.text()) else {
            continue;
        };
        let message = format!(
            "\"{}\" ends with a period; on screen it reads better without.",
            text.label
        );
        let summary = format!(
            "Remove the period from \"{}\"",
            crate::text::label(Some(&fixed))
        );
        let fix = rewrite(text, summary, fixed);
        findings.add(
            finding_on("trailing-period", text, message)
                .fix_or_hint(fix, "Unlock it to drop the period."),
        );
    }
}

pub(crate) fn dot_separators(context: &Context, findings: &mut Findings) {
    for text in &context.texts {
        let is_code = context.family_of(text.item).is_mono;
        let Some(fixed) = without_dots(text.text(), is_code) else {
            continue;
        };
        let message = format!(
            "\"{}\" separates words with dots, which reads as generated; use commas or line breaks.",
            text.label
        );
        let summary = format!("Use commas in \"{}\"", crate::text::label(Some(&fixed)));
        let fix = rewrite(text, summary, fixed);
        findings.add(
            finding_on("dot-separators", text, message)
                .fix_or_hint(fix, "Unlock it to swap the dots for commas."),
        );
    }
}

fn rewrite(text: &ShownText, summary: String, fixed: String) -> Option<Fix> {
    let ops = vec![update(text.item, field("text", fixed))];
    (!text.is_locked()).then(|| Fix::new(summary, ops))
}

pub(crate) fn filler_phrases(context: &Context, findings: &mut Findings) {
    for text in &context.texts {
        let found = fillers_in(text.text());
        if found.is_empty() {
            continue;
        }
        let found: Vec<_> = found.iter().map(|phrase| format!("\"{phrase}\"")).collect();
        let message = format!(
            "\"{}\" uses {}, which could describe any product.",
            text.label,
            found.join(" and ")
        );
        findings.add(
            finding_on("filler-phrases", text, message)
                .hint("Say the specific thing it does, the way you'd tell another dev."),
        );
    }
}

/// Names the first stretch where more texts than that show together. A kicker with its title is one.
pub(crate) fn crowded_text(context: &Context, findings: &mut Findings) {
    let mut turns: Vec<(Frame, bool, usize)> = Vec::new();
    for (index, text) in context.texts.iter().enumerate() {
        if !context.is_footnote(text) {
            turns.push((text.start, true, index));
            turns.push((text.end(), false, index));
        }
    }
    turns.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut shown: Vec<usize> = Vec::new();
    for (frame, appears, index) in turns {
        if !appears {
            shown.retain(|other| *other != index);
            continue;
        }
        shown.push(index);
        let texts: Vec<_> = shown.iter().map(|index| &context.texts[*index]).collect();
        let count = ideas(context, &texts);
        if count > TEXTS_AT_ONCE {
            findings.add(crowd(context, &texts, count, frame));
            return;
        }
    }
}

fn ideas(context: &Context, texts: &[&ShownText]) -> usize {
    let firsts = texts.iter().map(|text| {
        let first = context.halves(text).next();
        first.map(|first| first.item.id.as_str())
    });
    firsts.collect::<HashSet<_>>().len()
}

fn crowd(context: &Context, texts: &[&ShownText], count: usize, frame: Frame) -> Finding {
    let message = format!(
        "{count} texts are on screen together at {}; one idea per frame reads better.",
        context.seconds(frame)
    );
    Finding::new("crowded-text", message)
        .items(texts.iter().map(|text| text.item.id.clone()).collect())
        .at(frame)
        .over(frame, first_of(texts.iter().map(|text| text.end())))
        .hint("Keep a title and at most one supporting line; move the rest to another moment or into the post.")
}

#[derive(Default)]
struct Face<'a, 'b> {
    name: &'a str,
    texts: Vec<&'b ShownText<'a>>,
    /// How many texts ask for it by each name.
    tokens: IndexMap<&'a str, usize>,
}

pub(crate) fn one_typeface(context: &Context, findings: &mut Findings) {
    let mut faces: IndexMap<&str, Face> = IndexMap::new();
    for text in &context.texts {
        let family = context.family_of(text.item);
        if family.is_mono {
            continue;
        }
        let face = faces.entry(family.key).or_insert_with(|| Face {
            name: family.name,
            ..Face::default()
        });
        face.texts.push(text);
        *face.tokens.entry(family.token).or_default() += 1;
    }
    if faces.len() < 2 {
        return;
    }
    faces.sort_by_cached_key(|_, face| Reverse(face.texts.len()));
    let names: Vec<_> = faces.values().map(|face| face.name.to_owned()).collect();
    let (main_key, main) = faces.get_index(0).expect("there are at least two");
    let token = if *main_key == "sans" {
        "DM Sans"
    } else {
        most_used(&main.tokens)
    };
    let others: Vec<_> = faces
        .values()
        .skip(1)
        .flat_map(|face| face.texts.iter().copied())
        .collect();
    let message = format!(
        "Text uses {} typefaces ({}); one family with a real size scale looks designed.",
        names.len(),
        last_with_and(&names)
    );
    let finding = Finding::new("one-typeface", message)
        .items(others.iter().map(|text| text.item.id.clone()).collect())
        .at(first_of(others.iter().map(|text| text.start)));
    findings.add(finding.fix_or_hint(
        one_face_fix(&others, token, main.name),
        "Pick one in the Style tab's font list and use it for every text.",
    ));
}

/// The first of those used most.
fn most_used<'a>(tokens: &IndexMap<&'a str, usize>) -> &'a str {
    let most = tokens.values().copied().max();
    let mut names = tokens.iter().filter(|(_, count)| Some(**count) == most);
    names.next().map_or("", |(token, _)| token)
}

fn one_face_fix(texts: &[&ShownText], token: &str, name: &str) -> Option<Fix> {
    let unlocked = texts.iter().filter(|text| !text.is_locked());
    let ops: Vec<_> = unlocked
        .map(|text| restyle(text, "font", token.into()))
        .collect();
    let summary = format!("Set {} text{} in {name}", ops.len(), plural(ops.len()));
    (!ops.is_empty()).then(|| Fix::new(summary, ops))
}

fn restyle(text: &ShownText, key: &str, value: serde_json::Value) -> uncut_model::Op {
    let mut style: Object = text.item.style.clone().unwrap_or_default();
    style.insert(key.to_owned(), value);
    update(text.item, field("style", style))
}

pub(crate) fn small_text(context: &Context, findings: &mut Findings) {
    let smallest = round(SMALLEST_SIZE * context.scale);
    for text in with_words(context) {
        let size = text.placement.size;
        if size >= smallest - 0.5 {
            continue;
        }
        let message = format!(
            "\"{}\" is {} px, below the {} px that still reads on a phone.",
            text.label,
            to_text(round(size)),
            to_text(smallest)
        );
        let summary = format!("Make \"{}\" {} px", text.label, to_text(smallest));
        let ops = vec![restyle(text, "size", number(smallest))];
        let fix = (!text.is_locked()).then(|| Fix::new(summary, ops));
        findings.add(
            finding_on("small-text", text, message)
                .fix_or_hint(fix, "Unlock it to make it bigger."),
        );
    }
}

pub(crate) fn text_edge(context: &Context, findings: &mut Findings) {
    let project = context.project;
    let margin = safe_margin(&project.canvas, project.theme.as_ref());
    for text in with_words(context) {
        let sides = sides_too_close(context, text, margin / 2.0);
        if sides.is_empty() {
            continue;
        }
        let message = format!(
            "\"{}\" is about at the {} edge of the frame; feeds crop and overlay there.",
            text.label,
            sides.join(" and ")
        );
        let hint = format!(
            "Keep it at least {} px from the edges (the safe margin).",
            to_text(round(margin))
        );
        findings.add(finding_on("text-edge", text, message).hint(hint));
    }
}

fn sides_too_close(context: &Context, text: &ShownText, margin: f64) -> Vec<&'static str> {
    let canvas = &context.project.canvas;
    let place = text.placement;
    let align = align_of(text);
    let lines = text.text().split('\n').count() as f64;
    let bottom = place.y + lines * place.size * line_height_of(text);
    let ends_right = |w: f64| place.x + w > canvas.width - margin && align == Align::Right;
    let sides = [
        (
            "left",
            place.x < margin && (align == Align::Left || place.w.is_none()),
        ),
        ("top", place.y < margin),
        ("right", place.w.is_some_and(ends_right)),
        ("bottom", bottom > canvas.height - margin),
    ];
    named(&sides)
}

/// The names of the sides that hold.
pub(super) fn named(sides: &[(&'static str, bool)]) -> Vec<&'static str> {
    let holding = sides.iter().filter(|(_, holds)| *holds);
    holding.map(|(name, _)| *name).collect()
}

pub(super) fn align_of(text: &ShownText) -> Align {
    let style = text.item.style.as_ref();
    let own = style.and_then(|style| Align::parse(style.get("align")?.as_str()?));
    own.or(look_of(style).align).unwrap_or(Align::Left)
}

pub(super) fn line_height_of(text: &ShownText) -> f64 {
    let style = text.item.style.as_ref();
    let own = style.and_then(|style| style.get("lineHeight")?.as_f64());
    own.unwrap_or(look_of(style).line_height)
}
