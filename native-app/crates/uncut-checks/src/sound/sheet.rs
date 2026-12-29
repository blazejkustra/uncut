use std::collections::HashSet;

use uncut_compat::number::{round, to_fixed, to_text};
use uncut_model::{Id, Project};

use super::events::{Events, VisualEvent};
use super::parts::{Effect, Music, SoundParts};
use super::profile::SoundProfile;
use crate::context::{Context, Lane, duck_of, frame_text, plural};
use crate::text::decibels;

/// The sound as lines, for those who can't hear it: the music, the voices and every effect with
/// what it lands on, then the counts. `speech_media` as in `Evidence`.
pub fn sound_sheet(
    project: &Project,
    speech_media: Option<&HashSet<Id>>,
    profile: SoundProfile,
) -> Vec<String> {
    let context = Context::new(project, speech_media, profile);
    let parts = SoundParts::new(&context);
    let events = Events::new(&context);
    let mut lines: Vec<_> = parts
        .music
        .iter()
        .map(|music| music_line(&context, music))
        .collect();
    lines.extend(
        context
            .lanes
            .iter()
            .filter_map(|lane| voice_line(&context, lane)),
    );
    let effects = parts.effects.iter();
    lines.extend(effects.map(|effect| effect_line(&context, &parts, &events, effect)));
    lines.push(count_line(&context, &parts));
    lines.push(format!("Sound profile {}.", profile.describe()));
    lines
}

fn music_line(context: &Context, music: &Music) -> String {
    let item = music.item;
    let tempo = music.sound.name.tempo;
    let has = |fade: Option<f64>| fade.is_some_and(|fade| fade != 0.0);
    let notes = [
        (has(item.fade_in), ", fades in"),
        (has(item.fade_out), ", fades out"),
        (duck_of(music.track).is_some(), ", ducked under the voice"),
    ];
    let notes = notes.iter().filter(|(holds, _)| *holds);
    format!(
        "music {} to {}: {}{}, at {}{}",
        context.seconds(music.start),
        context.seconds(music.start + item.duration),
        music.sound.media.name,
        tempo.map_or(String::new(), |tempo| format!(", {} BPM", to_text(tempo))),
        decibels(music.gain),
        notes.map(|(_, note)| *note).collect::<String>()
    )
}

fn voice_line(context: &Context, lane: &Lane) -> Option<String> {
    if !lane.is_on {
        return None;
    }
    let spoken: Vec<_> = lane
        .placed()
        .filter(|(_, item, _)| context.sound_of(item).is_some())
        .filter(|(_, item, _)| lane.is_speech || context.is_main_speech(item))
        .map(|(_, item, start)| {
            let end = context.seconds(start + item.duration);
            format!("{} to {end}", context.seconds(start))
        })
        .collect();
    let name = &lane.track.name;
    (!spoken.is_empty()).then(|| format!("voice on {name}: {}", spoken.join(", ")))
}

fn effect_line(context: &Context, parts: &SoundParts, events: &Events, effect: &Effect) -> String {
    let against = parts.music_at(effect.start).map(|music| {
        let difference = decibels(effect.gain - music.gain);
        format!(" ({difference} against the music)")
    });
    format!(
        "sound effect {} (f {}): {} ({}), {}, at {}{}; {}",
        context.seconds(effect.start),
        frame_text(effect.start),
        effect.label(),
        effect.sound.name.kind.as_str(),
        context.seconds(effect.item.duration),
        decibels(effect.gain),
        against.unwrap_or_default(),
        landing(&events.hit_by(effect, context.fps))
    )
}

fn landing(events: &[&VisualEvent]) -> String {
    if events.is_empty() {
        return "lands on nothing that changes on screen".to_owned();
    }
    let named = events.iter().take(2);
    let named: Vec<_> = named
        .map(|event| format!("{} (f {})", event.what, frame_text(event.frame)))
        .collect();
    format!("lands on {}", named.join(" and "))
}

fn count_line(context: &Context, parts: &SoundParts) -> String {
    let count = parts.effects.len();
    if count == 0 && parts.music.is_empty() {
        return "No music and no sound effects.".to_owned();
    }
    let length = f64::max(1.0, context.end);
    let rate = round(count as f64 / (length / context.fps) * 100.0) / 10.0;
    let bar = match (context.profile, context.profile.limits()) {
        (SoundProfile::Music, _) => {
            "the user asked for the music only, so none are wanted".to_owned()
        }
        (_, Some(limits)) => format!("the bar is at most {}", to_text(limits.per_10_seconds)),
        (_, None) => "no limit for this video".to_owned(),
    };
    format!(
        "{count} sound effect{} in {} ({} per 10 s; {bar}), {} different",
        plural(count),
        context.seconds(length),
        to_fixed(rate, 1),
        parts.different_effects()
    )
}
