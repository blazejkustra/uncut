use indexmap::IndexMap;
use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::{round, to_fixed, to_text};
use uncut_model::{Frame, Id, Item, ItemType, JsonField, Object, Track, TrackKind, UpdateTrack};

use super::Findings;
use super::motion::number_field;
use crate::check::{Finding, Fix};
use crate::context::{Context, Lane, duck_of, field, first_of, frame_text, is_locked, update};
use crate::evidence::Missing;
use crate::sound::{
    Effect, Events, Limits, SLOWEST_FAST_TEMPO, SfxKind, SoundParts, SoundProfile, VisualEvent,
};
use crate::text::decibels;

/// A volume key at or under this level starts or ends a fade.
const SILENT_DB: f64 = -40.0;
/// Where a fix puts an effect.
const FIXED_UNDER_DB: f64 = 9.0;
const LOWEST_GAIN_DB: f64 = -60.0;
const FAST_CUT_SECONDS: f64 = 2.0;
const NAMED_EFFECTS: usize = 4;

pub(crate) fn silent(context: &Context, findings: &mut Findings) {
    let mut lanes = context.lanes.iter();
    let is_heard = lanes.any(|lane| lane.is_on && context.sounds(lane.track));
    if context.end > 0.0 && !is_heard {
        let message = "Nothing makes a sound, so the export carries a silent track.";
        findings.add(Finding::new("silent", message).hint(
            "Add a track from the Audio tab's library whose tempo fits the cutting, with fades.",
        ));
    }
}

pub(crate) fn music_fades(context: &Context, findings: &mut Findings) {
    let lanes = context.lanes.iter().filter(|lane| lane.is_music);
    for (track, item, start) in lanes.flat_map(|lane| lane.placed()) {
        let is_music = item.item_type == ItemType::Audio
            && context.sound_of(item).is_some()
            && context.clip_track(item).is_none();
        if is_music {
            findings
                .found
                .extend(cold_edges(context, track, item, start));
        }
    }
}

fn cold_edges(context: &Context, track: &Track, item: &Item, start: Frame) -> Option<Finding> {
    let end = start + item.duration;
    let is_set = |fade: Option<Frame>| fade.is_some_and(|fade| fade != 0.0);
    let [keyed_in, keyed_out] = keyed_fades(item);
    let starts_cold = !is_set(item.fade_in) && !keyed_in && start == 0.0;
    let stops_cold = !is_set(item.fade_out) && !keyed_out && end >= context.end;
    let (what, how) = match (starts_cold, stops_cold) {
        (true, true) => ("starts and stops cold", "in and out"),
        (true, false) => ("starts cold", "in"),
        (false, true) => ("stops cold", "out"),
        (false, false) => return None,
    };
    let longest = (item.duration / 4.0).floor();
    let mut set = Object::new();
    for (is_cold, name, seconds) in [(starts_cold, "fadeIn", 1.0), (stops_cold, "fadeOut", 2.0)] {
        let fade = longest.min(seconds * context.fps);
        if is_cold && fade > 0.0 {
            set.insert(name.to_owned(), number(fade));
        }
    }
    let sound = context.media_of(item);
    let name = sound.map_or(&item.id, |sound| &sound.media.name);
    let can_fix = !set.is_empty() && !is_locked(track, item);
    let fix = Fix::new(format!("Fade {name} {how}"), vec![update(item, set)]);
    let message = format!("{name} {what}; a short fade sounds finished.");
    let finding = Finding::new(format!("music-fades:{}", item.id), message)
        .item(&item.id)
        .at(if starts_cold { start } else { end - 1.0 });
    Some(finding.fix_or_hint(
        can_fix.then_some(fix),
        "Add a fade in the Inspector's Fades row.",
    ))
}

/// Whether volume keys fade an item in and out.
fn keyed_fades(item: &Item) -> [bool; 2] {
    let mut keys: Vec<_> = item.gain_keys.iter().flatten().collect();
    keys.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    [keys.first(), keys.last()].map(|key| key.is_some_and(|key| key.db <= SILENT_DB))
}

pub(crate) fn music_ducking(context: &Context, findings: &mut Findings) {
    for lane in &context.lanes {
        let is_loud_music = lane.is_music
            && lane.is_on
            && duck_of(lane.track).is_none()
            && context.sounds(lane.track);
        if !is_loud_music {
            continue;
        }
        if !context.knows_speech {
            findings.miss(Missing::SpeechMedia);
        }
        let voices = voices_over(context, lane);
        if !voices.is_empty() {
            findings.add(covered_voices(lane, &voices));
        }
    }
}

/// The heard tracks with speech while a track plays.
fn voices_over<'a, 'b>(context: &'b Context<'a>, music: &Lane<'a>) -> Vec<&'b Lane<'a>> {
    let mut spans: Vec<_> = music
        .placed()
        .map(|(_, item, start)| (start, start + item.duration))
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let plays_during = |from: Frame, to: Frame| {
        let started = spans.partition_point(|(start, _)| *start < to);
        spans[..started].iter().rev().any(|(_, end)| *end > from)
    };
    let speaks = |lane: &Lane| {
        lane.placed().any(|(_, item, start)| {
            context.sound_of(item).is_some()
                && (lane.is_speech || context.is_main_speech(item))
                && plays_during(start, start + item.duration)
        })
    };
    let others = context
        .lanes
        .iter()
        .filter(|lane| lane.is_on && lane.track.id != music.track.id);
    others.filter(|lane| speaks(lane)).collect()
}

fn covered_voices(music: &Lane, voices: &[&Lane]) -> Finding {
    let track = music.track;
    let names: Vec<_> = voices.iter().map(|lane| lane.track.name.as_str()).collect();
    let names = names.join(" and ");
    let under: Vec<_> = voices.iter().map(|lane| lane.track.id.as_str()).collect();
    let message = format!(
        "{} plays under {names} at full level; ducking keeps the voice clear.",
        track.name
    );
    let set = field("mixer", ducked_mixer(track, &under));
    let op = UpdateTrack::new(track.id.clone(), set);
    let fix = Fix::new(
        format!("Duck {} under {names}", track.name),
        vec![op.into()],
    );
    let ids: Vec<Id> = track.items.iter().map(|item| item.id.clone()).collect();
    Finding::new(format!("music-ducking:{}", track.id), message)
        .items(ids)
        .at(first_of(music.starts.iter().copied()))
        .fix_or_hint(
            (track.locked != Some(true)).then_some(fix),
            "Unlock the track, then add Duck in the Mixer.",
        )
}

fn ducked_mixer(track: &Track, under: &[&str]) -> Value {
    let mut mixer = match track.mixer.as_ref().map(JsonField::to_value) {
        Some(Value::Object(mixer)) => mixer,
        _ => Object::new(),
    };
    let duck = json!({
        "module": "audio.duck",
        "params": { "under": under, "amountDb": -12, "attackMs": 250, "releaseMs": 600 },
    });
    let mut effects = match mixer.shift_remove("effects") {
        Some(Value::Array(effects)) => effects,
        _ => Vec::new(),
    };
    effects.push(duck);
    mixer.insert("effects".to_owned(), effects.into());
    Value::Object(mixer)
}

pub(crate) fn sound_design(context: &Context, findings: &mut Findings) {
    let Some(limits) = context.profile.limits() else {
        return;
    };
    if !context.knows_speech && context.lanes.iter().any(|lane| may_speak(context, lane)) {
        findings.miss(Missing::SpeechMedia);
    }
    let mut parts = SoundParts::new(context);
    if context.profile == SoundProfile::Music {
        findings.found.extend(unwanted(context, &parts.effects));
        parts.effects.clear();
    }
    let events = Events::new(context);
    findings
        .found
        .extend(too_dense(context, &limits, &parts.effects));
    repeated(context, &limits, &parts.effects, findings);
    findings
        .found
        .extend(too_many_hits(context, &limits, &parts.effects));
    for effect in &parts.effects {
        findings
            .found
            .extend(too_loud(context, &limits, &parts, effect));
        findings
            .found
            .extend(off_the_picture(context, &limits, &events, effect));
        if limits.is_picky && effect.sound.name.kind == SfxKind::Meme {
            findings.add(meme(context, effect));
        }
    }
    findings.found.extend(too_slow(context, &parts, &events));
}

/// Whether a track could hold a voice that would be taken for effects or music.
fn may_speak(context: &Context, lane: &Lane) -> bool {
    let is_unknown = |item: &Item| {
        let sound = context.sound_of(item);
        sound.is_some_and(|sound| sound.name.bundled.is_none() && !sound.name.is_effect)
    };
    lane.track.kind == TrackKind::Audio
        && lane.is_on
        && !lane.is_music
        && !lane.is_speech
        && lane.track.items.iter().any(|item| is_unknown(item))
}

fn name_at(context: &Context, effect: &Effect) -> String {
    format!("{} at {}", effect.label(), context.seconds(effect.start))
}

fn ids<'a>(effects: impl Iterator<Item = &'a Effect<'a>>) -> Vec<Id> {
    effects.map(|effect| effect.item.id.clone()).collect()
}

/// The user asked for the music only.
fn unwanted(context: &Context, effects: &[Effect]) -> Option<Finding> {
    let first = effects.first()?.start;
    let count = effects.len();
    let named: Vec<_> = effects
        .iter()
        .take(NAMED_EFFECTS)
        .map(|effect| name_at(context, effect))
        .collect();
    let message = format!(
        "The user asked for the music only, but {count} sound effect{} on the timeline ({}{}).",
        if count == 1 { " is" } else { "s are" },
        named.join(", "),
        if count > NAMED_EFFECTS { ", …" } else { "" }
    );
    Some(
        Finding::new(format!("sound:music-only:{}", frame_text(first)), message)
            .items(ids(effects.iter()))
            .at(first)
            .hint("Delete them; let the cuts and moves land on the music's beats instead."),
    )
}

/// The first of the stretches of `length` frames in which most effects start.
fn busiest<'a, 'b>(effects: &'b [&'b Effect<'a>], length: Frame) -> &'b [&'b Effect<'a>] {
    let mut busiest = &effects[..0];
    let mut first = 0;
    for (last, effect) in effects.iter().enumerate() {
        while effect.start - effects[first].start >= length {
            first += 1;
        }
        if last + 1 - first > busiest.len() {
            busiest = &effects[first..=last];
        }
    }
    busiest
}

/// The effects from the first to the last frame of a stretch, with all that start on those.
fn around<'a, 'b>(
    effects: &'b [&'b Effect<'a>],
    stretch: &[&Effect],
) -> Option<(Frame, Frame, Vec<&'b Effect<'a>>)> {
    let (from, to) = (stretch.first()?.start, stretch.last()?.start);
    let within = effects.iter().copied();
    let within = within.filter(|effect| effect.start >= from && effect.start <= to);
    Some((from, to, within.collect()))
}

/// A video under 10 s may have fewer, in proportion, but always two.
fn too_dense(context: &Context, limits: &Limits, effects: &[Effect]) -> Option<Finding> {
    let window = 10.0 * context.fps;
    let effects: Vec<_> = effects.iter().collect();
    let dense = busiest(&effects, window);
    let judged = window.min(context.end.max(1.0));
    let most = f64::max(2.0, (limits.per_10_seconds * judged / window).floor());
    if dense.len() as f64 <= most {
        return None;
    }
    let (from, to, within) = around(&effects, dense)?;
    let message = format!(
        "{} sound effects start between {} and {}; at most {} in any {}, so each one means something.",
        dense.len(),
        context.seconds(from),
        context.seconds(to),
        to_text(most),
        context.seconds(judged)
    );
    Some(
        Finding::new(format!("sound:density:{}", frame_text(from)), message)
            .items(ids(within.into_iter()))
            .at(from)
            .over(from, to + 1.0)
            .hint("Keep the effects on the moments that matter (the reveal, a real click, the end card) and delete the rest; a cut on the beat needs no whoosh."),
    )
}

fn repeated(context: &Context, limits: &Limits, effects: &[Effect], findings: &mut Findings) {
    let mut by_sound: IndexMap<&str, Vec<&Effect>> = IndexMap::new();
    for effect in effects {
        by_sound.entry(effect.identity()).or_default().push(effect);
    }
    for (sound, uses) in by_sound {
        if uses.len() < limits.repeats {
            continue;
        }
        let times: Vec<_> = uses
            .iter()
            .map(|effect| context.seconds(effect.start))
            .collect();
        let message = format!(
            "{} plays {} times ({}); the same sound again and again reads as a template.",
            uses[0].label(),
            uses.len(),
            times.join(", ")
        );
        let hint = format!(
            "Keep it on at most {} real events, or use different sounds for different kinds of event.",
            limits.repeats - 1
        );
        findings.add(
            Finding::new(format!("sound:repeat:{sound}"), message)
                .items(ids(uses.iter().copied()))
                .at(uses[0].start)
                .hint(hint),
        );
    }
}

fn too_many_hits(context: &Context, limits: &Limits, effects: &[Effect]) -> Option<Finding> {
    let hits = effects.iter();
    let hits: Vec<_> = hits
        .filter(|effect| effect.sound.name.kind == SfxKind::Hit)
        .collect();
    let heavy = busiest(&hits, 15.0 * context.fps);
    if heavy.len() <= limits.hits {
        return None;
    }
    let (from, _, within) = around(&hits, heavy)?;
    let named: Vec<_> = within.iter().map(|hit| name_at(context, hit)).collect();
    let message = format!(
        "{} big hits ({}) within 15 s; a boom lands once, on the moment that matters most.",
        within.len(),
        named.join(", ")
    );
    Some(
        Finding::new(format!("sound:hits:{}", frame_text(from)), message)
            .items(ids(within.into_iter()))
            .at(from)
            .hint("Keep one hit for the reveal or the logo; the others go, or become something softer."),
    )
}

/// Only the level of the bundled sounds is known. Another file may be quiet already, so that is a
/// soft finding.
fn too_loud(
    context: &Context,
    limits: &Limits,
    parts: &SoundParts,
    effect: &Effect,
) -> Option<Finding> {
    let music = parts.music_at(effect.start)?.gain;
    if effect.gain - music <= -limits.under_db {
        return None;
    }
    let is_under = limits.under_db > 0.0;
    let target = if is_under {
        music - FIXED_UNDER_DB
    } else {
        music
    };
    let target = round((target - effect.track_gain) * 10.0) / 10.0;
    let summary = if is_under {
        let under = to_text(FIXED_UNDER_DB);
        format!("Put {} {under} dB under the music", effect.label())
    } else {
        format!("Put {} at the music's level", effect.label())
    };
    let can_fix = !is_locked(effect.track, effect.item) && target >= LOWEST_GAIN_DB;
    let ops = vec![update(effect.item, number_field("gainDb", target))];
    let kind = if effect.is_levelled() {
        "loud"
    } else {
        "level"
    };
    let key = format!("sound:{kind}:{}", effect.item.id);
    let finding = Finding::new(key, level_message(context, limits, effect, music))
        .item(&effect.item.id)
        .at(effect.start)
        .fix_or_hint(
            can_fix.then(|| Fix::new(summary, ops)),
            "Turn it down in the Inspector.",
        );
    Some(if effect.is_levelled() {
        finding
    } else {
        finding.info()
    })
}

fn level_message(context: &Context, limits: &Limits, effect: &Effect, music: f64) -> String {
    let levels = format!(
        "{} is at {} over music at {}",
        name_at(context, effect),
        decibels(effect.gain),
        decibels(music)
    );
    let is_under = limits.under_db > 0.0;
    let bound = to_text(limits.under_db.abs());
    match (effect.is_levelled(), is_under) {
        (true, true) => format!(
            "{levels}; effects sit {bound} to 12 dB under the music (the pack's effects are peak-normalised, so at the same gain they jump out)."
        ),
        (true, false) => {
            format!("{levels}, more than {bound} dB over it even for a loud edit.")
        }
        (false, _) => {
            let place = if is_under {
                format!("{bound} to 12 dB under")
            } else {
                format!("no more than {bound} dB over")
            };
            format!(
                "{levels}; its own loudness is unknown, so check it sits {place} the music (media_analyze loudness, or listen)."
            )
        }
    }
}

fn off_the_picture(
    context: &Context,
    limits: &Limits,
    events: &Events,
    effect: &Effect,
) -> Option<Finding> {
    let hit = events.hit_by(effect, context.fps);
    let Some(first) = hit.first() else {
        let is_hidden = context.profile == SoundProfile::Ui && is_in_graphic(context, effect);
        return (!is_hidden).then(|| lands_on_nothing(context, events, effect));
    };
    let is_click = effect.sound.name.kind == SfxKind::Ui && !effect.sound.name.is_keyboard;
    let is_on_text = hit.iter().all(|event| event.is_text);
    (limits.is_picky && is_click && is_on_text).then(|| click_on_text(context, effect, first))
}

/// A press inside a graphic lands on a change that only its frames show.
fn is_in_graphic(context: &Context, effect: &Effect) -> bool {
    let lanes = context.lanes.iter();
    let mut shown = lanes
        .filter(|lane| lane.track.hidden != Some(true))
        .flat_map(|lane| lane.placed());
    shown.any(|(_, item, start)| {
        item.item_type == ItemType::Graphic
            && start <= effect.start
            && effect.start < start + item.duration
    })
}

fn lands_on_nothing(context: &Context, events: &Events, effect: &Effect) -> Finding {
    let nearest = events.nearest(effect.start).map(|event| {
        let at = context.seconds(event.frame);
        format!(" (the nearest is {} at {at})", event.what)
    });
    let message = format!(
        "{} lands on nothing that changes on screen{}.",
        name_at(context, effect),
        nearest.unwrap_or_default()
    );
    let hint = match effect.sound.name.kind {
        SfxKind::Whoosh => {
            "Start a whoosh 1 to 2 frames before the cut or move it carries, or delete it."
        }
        SfxKind::Riser => "End a riser on the reveal it builds to, or delete it.",
        _ => "Move it onto the frame its event happens (1 to 2 frames early), or delete it.",
    };
    Finding::new(format!("sound:sync:{}", effect.item.id), message)
        .item(&effect.item.id)
        .at(effect.start)
        .hint(hint)
}

fn click_on_text(context: &Context, effect: &Effect, text: &VisualEvent) -> Finding {
    let message = format!(
        "{} clicks on a text ({}); a click belongs on a click the viewer sees, and a text arriving or typing isn't one.",
        name_at(context, effect),
        text.what
    );
    Finding::new(format!("sound:click-text:{}", effect.item.id), message)
        .item(&effect.item.id)
        .at(effect.start)
        .hint("Delete it, or put it where a cursor or a finger presses something.")
}

fn meme(context: &Context, effect: &Effect) -> Finding {
    let message = format!(
        "{} is a meme sound; use one only when the user asked for that joke.",
        name_at(context, effect)
    );
    Finding::new(format!("sound:meme:{}", effect.item.id), message)
        .item(&effect.item.id)
        .at(effect.start)
        .hint("Delete it unless the brief asks for meme humour.")
        .info()
}

/// Slow music under fast cuts.
fn too_slow(context: &Context, parts: &SoundParts, events: &Events) -> Option<Finding> {
    let long = f64::min(context.end.max(1.0), 8.0 * context.fps);
    let slow = parts.music.iter().find(|music| {
        let tempo = music.sound.name.tempo;
        tempo.is_some_and(|tempo| tempo < SLOWEST_FAST_TEMPO) && music.item.duration >= long
    })?;
    let tempo = slow.sound.name.tempo?;
    let cuts = events.cuts_in(slow.start, slow.start + slow.item.duration);
    let pace = slow.item.duration / context.fps / (cuts + 1) as f64;
    if cuts < 4 || pace >= FAST_CUT_SECONDS {
        return None;
    }
    let message = format!(
        "{} is {} BPM under something new every {} s; a slow loop under fast cutting feels sluggish.",
        slow.sound.media.name,
        to_text(tempo),
        to_fixed(pace, 1)
    );
    Some(
        Finding::new(format!("sound:pace:{}", slow.item.id), message)
            .item(&slow.item.id)
            .at(slow.start)
            .hint("Pick music whose tempo fits the cutting (110 to 130 BPM for a punchy promo) and cut on its beats (beat_grid), or slow the cutting down.")
            .info(),
    )
}
