use std::cmp::Reverse;
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::json::number;
use uncut_compat::number::{round, to_text};
use uncut_core::Timeline;
use uncut_model::transition::overlaps;
use uncut_model::{
    Frame, Item, ItemType, JsonField, MediaKind, Op, Project, SetTransition, TimedModule, TrackKind,
};

use super::Findings;
use crate::check::{Finding, Fix};
use crate::context::{Context, field, first_of, frame_text, is_locked, update};
use crate::text::last_with_and;

const SEEN_OPACITY: f64 = 0.5;
/// What a dip to black is called on the timeline.
const DIP: &str = "dip:";
const SAME_ENTRANCES: usize = 3;
const SHORT_TRANSITION_SECONDS: f64 = 0.3;

pub(crate) fn frame_one(context: &Context, findings: &mut Findings) {
    if context.end <= 0.0 {
        return;
    }
    let timeline = Timeline::new(&Arc::new(without_sequences(context.project)));
    let mut shown = timeline.visuals_at(0.0);
    shown.retain(|visual| !visual.item.id.starts_with(DIP));
    if shown.iter().any(|visual| visual.opacity >= SEEN_OPACITY) {
        return;
    }
    let fading: Vec<_> = context
        .shown_items()
        .filter(|(track, item, start)| *start == 0.0 && !is_locked(track, item))
        .filter(|(_, item, _)| move_in(item).is_some())
        .map(|(_, item, _)| item)
        .collect();
    let message = if shown.is_empty() {
        "Frame 1 is empty, so the thumbnail and the muted autoplay start on black."
    } else {
        "Frame 1 fades in from black, so the thumbnail and the muted autoplay start on an empty frame."
    };
    let ops: Vec<_> = fading.iter().map(|item| without_move_in(item)).collect();
    let fix = Fix::new("Start on a full frame (no fade in)", ops);
    let finding = Finding::new("frame-one", message)
        .items(fading.iter().map(|item| item.id.clone()).collect())
        .at(0.0);
    findings.add(finding.fix_or_hint(
        (!fading.is_empty()).then_some(fix),
        "Start on the claim: put footage or the first line on frame 1.",
    ));
}

/// A sequence counts as shown, whatever its own first frame holds.
fn without_sequences(project: &Project) -> Project {
    Project {
        sequences: None,
        ..project.clone()
    }
}

fn move_in(item: &Item) -> Option<&TimedModule> {
    item.animation.as_ref()?.get("in")
}

fn without_move_in(item: &Item) -> Op {
    let mut moves = item.animation.clone().unwrap_or_default();
    moves.shift_remove("in");
    let moves = if moves.is_empty() {
        Value::Null
    } else {
        moves.to_value()
    };
    update(item, field("animation", moves))
}

pub(crate) fn one_speed(context: &Context, findings: &mut Findings) {
    let mut clips: IndexMap<u64, (f64, Vec<&Item>, Frame)> = IndexMap::new();
    for (track, item, start) in context.shown_items() {
        let is_clip = track.kind == TrackKind::Video && item.item_type == ItemType::Clip;
        let sound = context.media_of(item).filter(|_| is_clip);
        if sound.is_none_or(|sound| sound.media.kind != MediaKind::Video) {
            continue;
        }
        let speed = item.speed.unwrap_or(1.0);
        let empty = (speed, Vec::new(), Frame::INFINITY);
        let (_, items, first) = clips.entry(speed.to_bits()).or_insert(empty);
        items.push(item);
        *first = first.min(start);
    }
    if clips.len() < 2 {
        return;
    }
    let mut speeds: Vec<_> = clips.values().map(|(speed, ..)| *speed).collect();
    speeds.sort_by(f64::total_cmp);
    let names: Vec<_> = speeds
        .iter()
        .map(|speed| format!("{}×", to_text(round(speed * 100.0) / 100.0)))
        .collect();
    let base = clips
        .values()
        .min_by_key(|(speed, items, _)| (Reverse(items.len()), *speed != 1.0))
        .map(|(speed, ..)| *speed);
    let odd = clips.values().filter(|(speed, ..)| Some(*speed) != base);
    let message = format!(
        "Clips play at {}. In a demo, viewers can't tell what runs at its real speed.",
        last_with_and(&names)
    );
    let items = odd.clone().flat_map(|(_, items, _)| items);
    findings.add(
        Finding::new("one-speed", message)
            .items(items.map(|item| item.id.clone()).collect())
            .at(first_of(odd.map(|(.., first)| *first)))
            .hint("If this is a demo, use one speed for all footage and say it once in the post (for example \"sped up 3×\"). In other videos this is fine."),
    );
}

pub(crate) fn same_entrance(context: &Context, findings: &mut Findings) {
    let texts: Vec<_> = context
        .texts
        .iter()
        .filter(|text| !text.label.is_empty())
        .collect();
    if texts.len() < SAME_ENTRANCES {
        return;
    }
    let module = |item| move_in(item).map(|module| module.module.as_str());
    let Some(first) = module(texts[0].item) else {
        return;
    };
    if texts.iter().any(|text| module(text.item) != Some(first)) {
        return;
    }
    let name = first.strip_prefix("move.").unwrap_or(first);
    let message = format!(
        "All {} texts enter with the same {} move, which looks templated.",
        texts.len(),
        name.replace('-', " ")
    );
    findings.add(
        Finding::new("same-entrance", message)
            .items(texts.iter().map(|text| text.item.id.clone()).collect())
            .at(texts[0].start)
            .hint("Let most text simply cut in, and keep a move for the one line that needs it."),
    );
}

pub(crate) fn long_transition(context: &Context, findings: &mut Findings) {
    let main = context.lanes.iter().filter(|lane| lane.track.is_main());
    for (track, item, start) in main.flat_map(|lane| lane.placed()) {
        let transition = item.transition_in.as_ref();
        let long = transition
            .filter(|transition| overlaps(&transition.module) && transition.duration > context.fps);
        let Some(long) = long else {
            continue;
        };
        let message = format!(
            "The {} transition into {} is long; hard cuts or very short crossfades keep the pace.",
            context.seconds(long.duration),
            item.name.as_deref().unwrap_or(&item.id)
        );
        let short = TimedModule {
            duration: f64::max(2.0, round(SHORT_TRANSITION_SECONDS * context.fps)),
            ..long.clone()
        };
        let op = SetTransition::new(item.id.clone(), short.to_value());
        let fix = Fix::new("Shorten the transition to 0.3 s", vec![op.into()]);
        findings.add(
            Finding::new(format!("long-transition:{}", item.id), message)
                .item(&item.id)
                .at(start)
                .fix((!is_locked(track, item)).then_some(fix)),
        );
    }
}

pub(crate) fn blank_gap(context: &Context, findings: &mut Findings) {
    let mut spans: Vec<_> = context
        .shown_items()
        .filter(|(_, item, _)| item.item_type != ItemType::Captions)
        .map(|(_, item, start)| (start, start + item.duration))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let shortest = round(context.fps / 5.0);
    let mut covered: Frame = 0.0;
    for (start, end) in spans {
        if covered > 0.0 && start > covered && start - covered >= shortest {
            let message = format!(
                "Nothing shows from {} to {}, so the video goes black there.",
                context.seconds(covered),
                context.seconds(start)
            );
            findings.add(
                Finding::new(format!("blank-gap:{}", frame_text(covered)), message)
                    .at(covered)
                    .over(covered, start)
                    .hint("Close the gap or fill it with footage."),
            );
        }
        covered = covered.max(end);
    }
}

/// A field of numbers for an update.
pub(crate) fn number_field(name: &str, value: f64) -> uncut_model::Object {
    field(name, number(value))
}
