//! Volumes, pans and the mixer in words.

use std::sync::LazyLock;

use serde_json::Value;
use uncut_compat::json::is_truthy;
use uncut_compat::number::{round, to_text};
use uncut_compat::pattern::{Regex, compile, compile_ignoring_case};
use uncut_model::Object;

use super::seconds_of;
use super::update::only_field;
use crate::params::Params;

const EQ: &str = "audio.eq";
const COMPRESSOR: &str = "audio.compressor";
const VOICE: &str = "audio.voice-enhance";
const DENOISE: &str = "audio.denoise";
const DUCK: &str = "audio.duck";
const LIMITER: &str = "audio.limiter";

const SOUND_FIELDS: [&str; 4] = ["gainDb", "fadeIn", "fadeOut", "gainKeys"];

static EFFECT_HINT: LazyLock<Regex> = LazyLock::new(|| {
    read(compile(
        r"^(Add|Remove|Move|Bypass|Turn on|Turn off|Set (EQ|Compressor|Voice|Noise removal|the master limiter|the loudness target)|Duck|Stop ducking)\b",
    ))
});
static PAN_HINT: LazyLock<Regex> = LazyLock::new(|| read(compile_ignoring_case(r"^pan\b")));
static SOLO_HINT: LazyLock<Regex> = LazyLock::new(|| read(compile_ignoring_case(r"^(un)?solo\b")));
static MUTE_HINT: LazyLock<Regex> = LazyLock::new(|| read(compile_ignoring_case(r"^(un)?mute\b")));
static VOLUME_HINT: LazyLock<Regex> = LazyLock::new(|| read(compile_ignoring_case(r"\bvolume\b")));
static CHECK_HINT: LazyLock<Regex> = LazyLock::new(|| read(compile("^Turn (off|on) the check ")));
static VERB: LazyLock<Regex> = LazyLock::new(|| {
    read(compile(
        r"^(Add|Remove|Move|Bypass|Turn on|Turn off|Duck|Stop ducking)\b",
    ))
});

fn read<E: std::fmt::Debug>(pattern: Result<Regex, E>) -> Regex {
    pattern.expect("the pattern is a constant")
}

/// A summary in the past tense: "Added EQ to Music".
pub fn in_the_past(hint: &str) -> String {
    let past = |verb: &str| match verb {
        "Add" => "Added",
        "Remove" => "Removed",
        "Move" => "Moved",
        "Bypass" => "Bypassed",
        "Turn on" => "Turned on",
        "Turn off" => "Turned off",
        "Duck" => "Ducked",
        _ => "Stopped ducking",
    };
    match VERB.find(hint) {
        Some(verb) => format!("{}{}", past(verb.as_str()), &hint[verb.end()..]),
        None => hint.to_owned(),
    }
}

/// "−6 dB", "+3.5 dB", "0 dB", or "−∞ dB (silent)" from −60 down.
fn volume_words(db: Option<&Value>) -> String {
    let db = db.and_then(Value::as_f64).unwrap_or(0.0);
    if db <= -60.0 {
        return "−∞ dB (silent)".to_owned();
    }
    signed_db(round(db * 10.0) / 10.0)
}

fn signed_db(db: f64) -> String {
    let sign = match db {
        db if db < 0.0 => "−",
        db if db > 0.0 => "+",
        _ => "",
    };
    format!("{sign}{} dB", to_text((round(db * 10.0) / 10.0).abs()))
}

/// "centre", "30 % left"
fn pan_words(pan: Option<&Value>) -> String {
    match pan.and_then(Value::as_f64).filter(|pan| *pan != 0.0) {
        Some(pan) => {
            let side = if pan < 0.0 { "left" } else { "right" };
            format!("{} % {side}", to_text(round(pan.abs() * 100.0)))
        }
        None => "centre".to_owned(),
    }
}

/// Volume, fades and volume keys, when an update changes nothing else.
pub fn sound_line(label: &str, set: &Object, fps: f64) -> Option<String> {
    let is_sound = |key: &String| SOUND_FIELDS.contains(&key.as_str());
    if set.is_empty() || !set.keys().all(is_sound) {
        return None;
    }
    let fade = |frames: &Value| {
        let is_set = frames.as_f64().is_some_and(|frames| frames > 0.0);
        is_set.then(|| seconds_of(frames, fps).replacen('s', " s", 1))
    };
    let line = match only_field(set) {
        Some(("gainDb", db)) => format!("Set volume of {label} to {}", volume_words(Some(db))),
        Some(("fadeIn", frames)) => match fade(frames) {
            Some(seconds) => format!("Faded in {label} over {seconds}"),
            None => format!("Removed the fade in on {label}"),
        },
        Some(("fadeOut", frames)) => match fade(frames) {
            Some(seconds) => format!("Faded out {label} over {seconds}"),
            None => format!("Removed the fade out on {label}"),
        },
        _ => {
            let words = |(key, value): (&String, &Value)| match key.as_str() {
                "gainDb" => format!("volume {}", volume_words(Some(value))),
                "gainKeys" => format!("{} volume keys", value.as_array().map_or(0, Vec::len)),
                key => {
                    let way = if key == "fadeIn" { "in" } else { "out" };
                    match fade(value) {
                        Some(seconds) => format!("fade {way} {seconds}"),
                        None => format!("no fade {way}"),
                    }
                }
            };
            let parts: Vec<_> = set.iter().map(words).collect();
            format!("Changed the sound of {label}: {}", parts.join(", "))
        }
    };
    Some(line)
}

/// A track that is hidden, locked, or mixed anew. A mixer is replaced as a whole, so only the edit's
/// summary (`hint`) says which of its fields the user changed.
pub fn track_line(track: &str, set: &Object, hint: Option<&str>) -> Option<String> {
    let switch = |value: &Value, on: &str, off: &str| {
        let done = if *value == Value::Bool(true) { on } else { off };
        Some(format!("{done} track {track}"))
    };
    match only_field(set)? {
        ("hidden", value) => switch(value, "Hid", "Showed"),
        ("locked", value) => switch(value, "Locked", "Unlocked"),
        ("mixer", mixer) => mixer_line(track, mixer, hint),
        _ => None,
    }
}

fn mixer_line(track: &str, mixer: &Value, hint: Option<&str>) -> Option<String> {
    let field = |key: &str| mixer.get(key);
    let is_on = |key: &str| field(key) == Some(&Value::Bool(true));
    let is_panned = field("pan")
        .and_then(Value::as_f64)
        .is_some_and(|pan| pan != 0.0);
    let hints_at = |pattern: &Regex| hint.is_some_and(|hint| pattern.is_match(hint));
    if let Some(hint) = hint.filter(|hint| EFFECT_HINT.is_match(hint)) {
        return Some(in_the_past(hint));
    }
    let effects = field("effects").and_then(Value::as_array);
    if hint.is_none()
        && let Some(effects) = effects.filter(|effects| !effects.is_empty())
    {
        let volume = field("gainDb").filter(|db| db.is_number());
        let rest = [
            volume.map(|db| format!("volume {}", volume_words(Some(db)))),
            is_panned.then(|| format!("panned {}", pan_words(field("pan")))),
            is_on("mute").then(|| "muted".to_owned()),
            is_on("solo").then(|| "soloed".to_owned()),
        ];
        let rest: Vec<_> = rest.into_iter().flatten().collect();
        let rest = match rest.is_empty() {
            true => String::new(),
            false => format!("; {}", rest.join(", ")),
        };
        let effects = track_effects_words(effects);
        return Some(format!("Set effects of track {track}: {effects}{rest}"));
    }
    if hints_at(&PAN_HINT) {
        return Some(format!("Panned track {track} {}", pan_words(field("pan"))));
    }
    if hints_at(&SOLO_HINT) {
        let done = if is_on("solo") { "Soloed" } else { "Unsoloed" };
        return Some(format!("{done} track {track}"));
    }
    let names_volume = hints_at(&VOLUME_HINT);
    let is_about_mute = hints_at(&MUTE_HINT) || (!names_volume && field("gainDb").is_none());
    let mut extra = Vec::new();
    if hint.is_none() || !(is_about_mute || names_volume) {
        extra.extend(is_panned.then(|| format!("panned {}", pan_words(field("pan")))));
        extra.extend(is_on("solo").then(|| "soloed".to_owned()));
    }
    let after: String = extra.iter().map(|part| format!(", {part}")).collect();
    if !is_about_mute {
        let volume = volume_words(field("gainDb"));
        let muted = if is_on("mute") { " (muted)" } else { "" };
        return Some(format!(
            "Set volume of track {track} to {volume}{muted}{after}"
        ));
    }
    match field("mute") {
        Some(Value::Bool(true)) => Some(format!("Muted track {track}{after}")),
        Some(Value::Bool(false)) => Some(format!("Unmuted track {track}{after}")),
        _ if !extra.is_empty() => Some(format!("Set mixer of track {track}: {}", extra.join(", "))),
        _ if mixer.is_null() => Some(format!("Reset the mixer of track {track}")),
        _ => None,
    }
}

/// The master is replaced as a whole: without a summary, every part it now has.
pub fn master_line(master: &Value, hint: Option<&str>) -> Option<String> {
    if let Some(hint) = hint.filter(|hint| EFFECT_HINT.is_match(hint)) {
        return Some(in_the_past(hint));
    }
    let volume = master.get("gainDb");
    if hint.is_some_and(|hint| hint.starts_with("Set master volume")) {
        return Some(format!("Set master volume to {}", volume_words(volume)));
    }
    let target = master["loudness"]["targetLufs"].as_f64();
    let effects = master["effects"].as_array().into_iter().flatten();
    let limiter = effects
        .into_iter()
        .find(|effect| effect["module"] == LIMITER);
    let volume = volume.filter(|db| db.is_number());
    let parts = [
        volume.map(|db| format!("volume {}", volume_words(Some(db)))),
        target.map(|lufs| format!("loudness target {}", target_words(lufs))),
        limiter.map(|limiter| match is_bypassed(limiter) {
            true => "limiter off".to_owned(),
            false => format!("limiter {}", settings_words(limiter)),
        }),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    match (parts.len(), volume) {
        (0, _) => None,
        (1, Some(db)) => Some(format!("Set master volume to {}", volume_words(Some(db)))),
        _ => Some(format!("Set the master: {}", parts.join(", "))),
    }
}

/// A taste check that was turned off or on, by the summary of the switch.
pub fn check_line(hint: Option<&str>) -> Option<String> {
    let hint = hint.filter(|hint| CHECK_HINT.is_match(hint))?;
    Some(in_the_past(hint))
}

fn target_words(lufs: f64) -> String {
    let sign = if lufs < 0.0 { "−" } else { "" };
    let target = format!("{sign}{} LUFS", to_text((round(lufs * 10.0) / 10.0).abs()));
    let name = match lufs {
        -14.0 => "Normal",
        -16.0 => "Quieter",
        -23.0 => "Broadcast",
        _ => return target,
    };
    format!("{name} ({target})")
}

fn is_bypassed(effect: &Value) -> bool {
    effect.get("bypass").is_some_and(is_truthy)
}

fn track_effects_words(effects: &[Value]) -> String {
    let words = effects.iter().map(|effect| {
        let module = effect["module"].as_str().unwrap_or_default();
        let settings = settings_words(effect);
        let words = if module == DUCK {
            format!("ducking {settings}")
        } else {
            format!("{} ({settings})", effect_name(module))
        };
        let off = if is_bypassed(effect) { " bypassed" } else { "" };
        format!("{words}{off}")
    });
    words.collect::<Vec<_>>().join(", ")
}

fn effect_name(module: &str) -> &str {
    match module {
        EQ => "EQ",
        COMPRESSOR => "Compressor",
        VOICE => "Voice",
        DENOISE => "Noise removal",
        LIMITER => "Limiter",
        other => other,
    }
}

/// The settings of a track's effect or of the limiter: "low cut 80 Hz, +4 dB at 3.5 kHz".
fn settings_words(effect: &Value) -> String {
    let params = Params::new(effect["params"].as_object());
    match effect["module"].as_str().unwrap_or_default() {
        EQ => equalizer_words(params),
        COMPRESSOR => {
            let threshold = signed_db(params.number("thresholdDb", -60.0..=0.0, -18.0));
            let ratio = round(params.number("ratio", 1.0..=20.0, 3.0) * 10.0) / 10.0;
            let words = format!("{threshold}, {}:1", to_text(ratio));
            match params.number("makeupDb", 0.0..=24.0, 0.0) {
                0.0 => words,
                makeup => format!("{words}, make-up {}", signed_db(makeup)),
            }
        }
        VOICE | DENOISE => {
            let amount = params.number("amount", 0.0..=1.0, 0.5);
            format!("{} %", to_text(round(amount * 100.0)))
        }
        DUCK => {
            let under = params.get("under").and_then(Value::as_array);
            let under: Vec<_> = under
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let under = match under.join(", ") {
                none if none.is_empty() => "?".to_owned(),
                under => under,
            };
            let amount = signed_db(params.number("amountDb", -40.0..=0.0, -12.0));
            format!("under {under}, {amount}")
        }
        LIMITER => {
            let ceiling = signed_db(params.number("ceilingDb", -12.0..=0.0, -1.0));
            format!("ceiling {ceiling}TP")
        }
        _ => String::new(),
    }
}

fn equalizer_words(params: Params) -> String {
    let cut = |key: &str, least: f64, most: f64| {
        let is_set = params.get(key).is_some_and(Value::is_number);
        is_set.then(|| frequency_words(params.number(key, least..=most, least)))
    };
    let gain = |key: &str| {
        let db = params.number(key, -24.0..=24.0, 0.0);
        (db != 0.0).then(|| signed_db(db))
    };
    let middle = frequency_words(params.number("midHz", 100.0..=10000.0, 1000.0));
    let parts = [
        cut("lowCutHz", 20.0, 1000.0).map(|at| format!("low cut {at}")),
        gain("lowGainDb").map(|db| format!("low {db}")),
        gain("midGainDb").map(|db| format!("{db} at {middle}")),
        gain("highGainDb").map(|db| format!("high {db}")),
        cut("highCutHz", 1000.0, 20000.0).map(|at| format!("high cut {at}")),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    if parts.is_empty() {
        "flat".to_owned()
    } else {
        parts.join(", ")
    }
}

fn frequency_words(hertz: f64) -> String {
    if hertz >= 1000.0 {
        format!("{} kHz", to_text(round(hertz / 100.0) / 10.0))
    } else {
        format!("{} Hz", to_text(round(hertz)))
    }
}
