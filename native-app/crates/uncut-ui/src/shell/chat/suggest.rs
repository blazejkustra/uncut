//! What `@` and `/` find while you type.

use uncut_core::plan::transition_name;
use uncut_model::shader::SHADER_EFFECT;
use uncut_model::{MediaKind, ModuleUse};
use uncut_protocol::TemplateInfo;

use crate::agent::{Chip, ChipKind, Skill};
use crate::number::{clock, typed_time};
use crate::timeline::board::{Board, Clip, ClipKind};
use crate::values::effects::effect;

const MOST: usize = 7;
const MOST_BRIEFS: usize = 8;
const MOST_SKILLS: usize = 20;
const MOST_OF_CLAUDE: usize = 12;

/// The word being typed after `@` or `/`, and where its sign is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Query<'a> {
    pub sign: char,
    pub at: usize,
    pub text: &'a str,
}

pub fn query(text: &str, cursor: usize) -> Option<Query<'_>> {
    let before = text.get(..cursor)?;
    let at = before.rfind(['@', '/'])?;
    let starts_word = before[..at]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    let word = &before[at + 1..];
    let is_word = !word.contains('\n') && word.split(' ').count() <= 3 && !word.ends_with("  ");
    (starts_word && is_word).then(|| Query {
        sign: before[at..].chars().next().unwrap_or('@'),
        at,
        text: word,
    })
}

/// The second of its media in the middle of a clip.
fn picture_of(clip: &Clip, fps: f64) -> Option<(String, f64)> {
    let media = clip.media.as_ref()?;
    let is_seen = media.kind != MediaKind::Audio && clip.kind == ClipKind::Video;
    let middle = clip.source_in + clip.duration * clip.speed() / 2.0;
    is_seen.then(|| (media.id.clone(), middle / fps))
}

pub fn item_chip(clip: &Clip, fps: f64) -> Chip {
    Chip {
        kind: ChipKind::Item(clip.id().to_string()),
        label: clip.name.to_string(),
        frame: Some(clip.start),
        picture: picture_of(clip, fps),
    }
}

pub fn effect_chip(clip: &Clip, used: &ModuleUse, fps: f64) -> Option<Chip> {
    let of_shader = || used.params.as_ref()?.get("name")?.as_str();
    let name = match used.module == SHADER_EFFECT {
        true => of_shader()?,
        false => effect(&used.module)?.name,
    };
    Some(Chip {
        kind: ChipKind::Effect(clip.id().to_string(), used.module.clone()),
        label: format!("{name} on {}", clip.name),
        ..item_chip(clip, fps)
    })
}

pub fn transition_chip(clip: &Clip, fps: f64) -> Option<Chip> {
    let name = transition_name(&clip.item.transition_in.as_ref()?.module);
    Some(Chip {
        kind: ChipKind::Transition(clip.id().to_string()),
        label: format!("{name} into {}", clip.name),
        ..item_chip(clip, fps)
    })
}

/// The effects of a clip and how it comes in.
fn made_to(clip: &Clip, fps: f64) -> Vec<Chip> {
    let effects = clip.item.effects.iter().flatten();
    let effects = effects.filter_map(|used| effect_chip(clip, used, fps));
    effects.chain(transition_chip(clip, fps)).collect()
}

const MOST_QUOTED: usize = 80;

/// What is said, as far as a chip can hold it, and when it is said.
pub fn words_chip(text: &str, frame: f64, fps: f64) -> Chip {
    let quoted: String = text.chars().take(MOST_QUOTED).collect();
    let more = if quoted.len() < text.len() { "…" } else { "" };
    Chip {
        label: format!("“{quoted}{more}” at {}", clock(frame / fps)),
        ..moment_chip(frame, fps)
    }
}

/// Its name is its time, so that two moments in one message have two names.
pub fn moment_chip(frame: f64, fps: f64) -> Chip {
    Chip {
        kind: ChipKind::Moment,
        label: clock(frame / fps),
        frame: Some(frame),
        picture: None,
    }
}

fn all_of(board: &Board, fps: f64) -> Vec<Chip> {
    let project = &board.project;
    let media = project.media.iter().map(|media| Chip {
        kind: ChipKind::Media(media.id.clone()),
        label: media.name.clone(),
        frame: None,
        picture: (media.kind != MediaKind::Audio).then(|| (media.id.clone(), 0.0)),
    });
    let tracks = board.lanes.iter().map(|lane| Chip {
        kind: ChipKind::Track(lane.id().to_string()),
        label: lane.track.name.clone(),
        frame: None,
        picture: None,
    });
    let markers = project.markers.iter().flatten().map(|marker| Chip {
        kind: ChipKind::Marker,
        label: marker.label.clone().unwrap_or("Marker".to_string()),
        frame: Some(marker.frame),
        picture: None,
    });
    let items = board.clips().map(|(_, clip)| item_chip(clip, fps));
    let made = board.clips().flat_map(|(_, clip)| made_to(clip, fps));
    media
        .chain(tracks)
        .chain(markers)
        .chain(items)
        .chain(made)
        .collect()
}

/// Those whose names start with the words come first.
pub fn points(board: &Board, fps: f64, text: &str) -> Vec<Chip> {
    let wanted = text.to_lowercase();
    if let Some(frame) = typed_time(text, fps).filter(|_| text.contains(':')) {
        return vec![moment_chip(frame.min(board.end), fps)];
    }
    let mut found: Vec<(bool, Chip)> = Vec::new();
    for chip in all_of(board, fps) {
        let name = chip.label.to_lowercase();
        let starts = name.starts_with(&wanted);
        if starts || name.contains(&format!(" {wanted}")) {
            found.push((!starts, chip));
        }
    }
    found.sort_by_key(|(is_later, _)| *is_later);
    found.into_iter().map(|(_, chip)| chip).take(MOST).collect()
}

/// Those that start with the words come first, then those with a word that does.
fn fitting<T>(all: impl Iterator<Item = (String, T)>, text: &str, most: usize) -> Vec<T> {
    let wanted = text.trim_end().to_lowercase();
    let ranked = all.filter_map(|(name, it)| {
        let name = name.to_lowercase();
        let mut later = name.split([' ', '-', ':', '_']).skip(1);
        let is_later = !name.starts_with(&wanted);
        let fits = !is_later || later.any(|word| word.starts_with(&wanted));
        fits.then_some((is_later, it))
    });
    let mut ranked: Vec<_> = ranked.collect();
    ranked.sort_by_key(|(is_later, _)| *is_later);
    ranked.into_iter().map(|(_, it)| it).take(most).collect()
}

/// What `/` offers: briefs, then the skills of Uncut and of the user, then those of Claude Code.
pub fn commands(briefs: &[TemplateInfo], skills: &[Skill], text: &str) -> Vec<(Chip, String)> {
    let chip = |kind, label: &str| Chip {
        kind,
        label: label.to_string(),
        frame: None,
        picture: None,
    };
    let briefs = briefs.iter().filter(|brief| brief.film.is_none());
    let briefs = briefs.map(|brief| {
        let shown = chip(ChipKind::Brief(brief.id.clone()), &brief.name);
        (brief.name.clone(), (shown, brief.description.clone()))
    });
    let of = |is_of_claude: bool| {
        let skills = skills
            .iter()
            .filter(move |it| it.is_of_claude == is_of_claude);
        skills.map(|skill| {
            let shown = chip(ChipKind::Skill(skill.id.clone()), &skill.name);
            (skill.name.clone(), (shown, skill.detail.clone()))
        })
    };
    let mut found = fitting(briefs, text, MOST_BRIEFS);
    found.extend(fitting(of(false), text, MOST_SKILLS));
    found.extend(fitting(of(true), text, MOST_OF_CLAUDE));
    found
}

/// What kind of thing it is, beside its name.
pub fn detail_of(chip: &Chip, fps: f64) -> String {
    let time = chip.frame.map(|frame| clock(frame / fps));
    match (&chip.kind, time) {
        (ChipKind::Media(_), _) => "Media".to_string(),
        (ChipKind::Track(_), _) => "Track".to_string(),
        (ChipKind::Effect(..), _) => "Effect".to_string(),
        (ChipKind::Transition(_), _) => "Transition".to_string(),
        (ChipKind::Moment, _) => "Moment".to_string(),
        (ChipKind::Range(..), _) => "Stretch".to_string(),
        (_, Some(time)) => time,
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::board::tests::sample;
    use uncut_model::JsonField;

    #[test]
    fn a_sign_at_the_start_of_a_word_asks() {
        let text = "Cut @blue ho";
        let found = query(text, text.len()).unwrap();
        assert_eq!((found.sign, found.at, found.text), ('@', 4, "blue ho"));
        assert_eq!(query("me@home", 7), None);
        assert_eq!(query("in 1/2", 6), None);
        assert_eq!(query("Cut it", 6), None);
        assert_eq!(query("@one two three four", 19), None);
    }

    #[test]
    fn a_time_is_a_moment_and_names_are_found_by_their_words() {
        let board = sample();
        let found = points(&board, 30.0, "0:01");
        assert_eq!(found, vec![moment_chip(30.0, 30.0)]);
        let lane = board.lanes[0].track.name.clone();
        let found = points(&board, 30.0, &lane.to_lowercase());
        assert!(found.iter().any(|chip| chip.label == lane));
    }

    #[test]
    fn transitions_and_effects_are_found_by_name() {
        let board = sample();
        let mut clip = board.clip("c").unwrap().clone();
        let found = points(&board, 30.0, "fade into");
        assert_eq!(found[0].kind, ChipKind::Transition("c".into()));
        let mut item = clip.item.as_ref().clone();
        let face_blur = serde_json::json!({ "module": "effect.face-blur" });
        item.effects = Some(vec![JsonField::from_value(face_blur).unwrap()]);
        clip.item = std::sync::Arc::new(item);
        let of_clip = ChipKind::Effect("c".into(), "effect.face-blur".into());
        assert_eq!(made_to(&clip, 30.0)[0].kind, of_clip);
    }
}
