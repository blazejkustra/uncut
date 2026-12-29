//! How strict the rules about sound are for a video: the user's own words first, then the plan's.

use std::sync::LazyLock;

use regex::Regex;
use uncut_compat::text::trim;
use uncut_protocol::agent::Brief;

use crate::js::head;

const LONGEST_REQUEST: usize = 8000;
const STRICT: &str = "strict";
const BY_TYPE: [(&str, &str); 11] = [
    ("launch-promo", STRICT),
    ("product-demo", STRICT),
    ("tutorial", "standard"),
    ("talk", "standard"),
    ("vlog", "standard"),
    ("social", "loose"),
    ("explainer", "standard"),
    ("music-video", "loose"),
    ("meme", "loose"),
    ("gaming", "loose"),
    ("other", "standard"),
];

struct Words {
    only_music: Regex,
    no_music: Regex,
    silent: Regex,
    /// "no sound", but also "no sound effects", which only rules those out.
    no_sound: Regex,
    subtle: Regex,
    dense: Regex,
}

static WORDS: LazyLock<Words> = LazyLock::new(|| {
    let compiled = |source: &str| {
        let source = format!("(?i){source}");
        Regex::new(&source).expect("the pattern is a constant")
    };
    Words {
        only_music: compiled(
            r"\b(music|song|track|soundtrack) only\b|\bonly (the |a |one )?(music|song|track|soundtrack)\b|\bno (added |extra |other )?(sound ?effects?|sfx|sound fx|foley|ui sounds?|click sounds?|clicks)\b|\bwithout (any )?(sound ?effects?|sfx)\b",
        ),
        no_music: compiled(r"\bno music\b|\bsilent\b|\bmuted\b"),
        silent: compiled(r"\bno (music|audio)\b|\bsilent\b|\bmuted\b"),
        no_sound: compiled(r"\bno sound\b( ?(effects?|fx|design))?"),
        subtle: compiled(
            r"\bsubtle sound|quiet sound|minimal sound|few sound effects|sound,? subtle",
        ),
        dense: compiled(
            r"\b(dense|loud|lots of|heavy) (sound|sfx|effects)|meme sounds|sound ?effects? everywhere",
        ),
    }
});

/// What the user asked for in a chat: the longest message, and the one of this turn.
pub fn request_of<'a>(messages: impl Iterator<Item = &'a str>, now: &str) -> String {
    let mut longest = "";
    for message in messages.map(trim) {
        if message.encode_utf16().count() > longest.encode_utf16().count() {
            longest = message;
        }
    }
    let now = trim(now);
    let shortened = |text: &str| match text.encode_utf16().count() > LONGEST_REQUEST {
        true => head(text, LONGEST_REQUEST) + " […]",
        false => text.to_owned(),
    };
    let mut parts = Vec::new();
    if !longest.is_empty() {
        parts.push(shortened(longest));
    }
    if !now.is_empty() && now != longest {
        parts.push(shortened(&format!("Then, this turn: {now}")));
    }
    parts.join("\n\n")
}

/// What a profile allows, for the agents.
pub fn sound_words(profile: &str) -> &'static str {
    match profile {
        "strict" => "strict: effects only on real visual events, few and quiet under the music",
        "standard" => "standard: a few effects where they help, none on every cut",
        "loose" => "loose: dense and loud effects are fine",
        "music" => "music only: no sound effects",
        _ => "off: the video is silent on purpose",
    }
}

/// How strict the critic is, in a few words.
pub fn sound_of<'a>(
    brief: &Brief,
    skills: &[String],
    messages: impl Iterator<Item = &'a str>,
) -> String {
    let request = request_of(messages, "");
    sound_words(sound_profile(Some(brief), skills, &request)).to_owned()
}

/// The name of the profile. Only the user's own words can say that there is nothing but music.
pub fn sound_profile(brief: Option<&Brief>, skills: &[String], request: &str) -> &'static str {
    let mut words = vec![request];
    if let Some(brief) = brief {
        words.extend([brief.film.as_str(), brief.visual.as_str()]);
        words.extend(brief.notes.as_deref());
        words.extend(brief.hard_lines.iter().map(String::as_str));
    }
    let all = words.join("\n");
    let is_silent = || {
        let mut quiet = WORDS.no_sound.captures_iter(&all);
        WORDS.silent.is_match(&all) || quiet.any(|found| found.get(1).is_none())
    };
    if WORDS.only_music.is_match(request) && !WORDS.no_music.is_match(request) {
        "music"
    } else if is_silent() {
        "off"
    } else if WORDS.subtle.is_match(&all) {
        STRICT
    } else if WORDS.dense.is_match(&all) {
        "loose"
    } else if skills.iter().any(|skill| skill == "sound-design") {
        STRICT
    } else {
        let kind = brief.and_then(|brief| brief.kind.as_deref());
        let known = BY_TYPE.iter().find(|(name, _)| Some(*name) == kind);
        known.map_or(STRICT, |(_, profile)| profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brief(film: &str, kind: &str) -> Brief {
        Brief {
            film: film.to_owned(),
            kind: Some(kind.to_owned()),
            ..Brief::default()
        }
    }

    #[test]
    fn the_users_words_come_first() {
        let tutorial = brief("A dense tutorial, music only", "tutorial");
        assert_eq!(sound_profile(Some(&tutorial), &[], ""), "standard");
        assert_eq!(
            sound_profile(Some(&tutorial), &[], "The song only"),
            "music"
        );
        assert_eq!(sound_profile(None, &[], "no sound effects please"), "music");
        assert_eq!(sound_profile(None, &[], "no sound at all"), "off");
        assert_eq!(
            sound_profile(None, &[], "no music, no sound effects"),
            "off"
        );
        assert_eq!(sound_profile(None, &[], "meme sounds"), "loose");
        assert_eq!(
            sound_profile(Some(&brief("A meme", "meme")), &[], ""),
            "loose"
        );
        assert_eq!(sound_profile(None, &[], "make a video"), "strict");
    }

    #[test]
    fn a_request_is_the_longest_message_and_the_newest() {
        let said = ["make a film about trains", "shorter"];
        let request = request_of(said.into_iter(), " shorter ");
        assert_eq!(
            request,
            "make a film about trains\n\nThen, this turn: shorter"
        );
        assert_eq!(request_of(["one"].into_iter(), "one"), "one");
    }
}
