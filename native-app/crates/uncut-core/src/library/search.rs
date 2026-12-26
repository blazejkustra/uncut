//! Search in people's words: other spellings, words that mean the same, and sounds with a name of
//! their own.

use std::borrow::Cow;
use std::collections::HashSet;

use uncut_compat::text;

use super::aliases::{SOUND_ALIASES, SoundAlias};

/// Words for the same sound, with doubled letters written once. A search finds any of its group.
const SYNONYMS: [&[&str]; 17] = [
    &["whosh", "swosh", "wosh", "swish", "swop", "whip", "swep"],
    &["swipe", "slide", "flick", "wipe"],
    &["click", "tap", "pres", "button", "mouse"],
    &["pop", "plop", "bubble", "blip", "drop"],
    &["bom", "impact", "hit", "thud", "bang", "punch", "thump"],
    &["riser", "rise", "build", "uplifter", "swel", "tension"],
    &["ding", "chime", "ping", "bel", "bong"],
    &["notification", "alert", "mesage"],
    &[
        "suces",
        "win",
        "achievement",
        "complete",
        "done",
        "confirm",
        "level",
    ],
    &["glitch", "distortion", "static", "interference", "stuter"],
    &["typing", "keyboard", "keys", "type", "keystroke"],
    &["aplause", "clap", "claping", "cheer"],
    &["laugh", "laughter", "laughing", "sitcom"],
    &["sparkle", "shimer", "twinkle", "magic", "shine"],
    &["eror", "wrong", "fail", "denied", "buzer"],
    &["camera", "shuter", "screnshot", "snap", "photo"],
    &["toggle", "switch"],
];

/// Added to a score for each sound that is free of conditions.
const PUBLIC_DOMAIN: f64 = 1.5;
/// What a sound that matches scores at least.
const LEAST_SCORE: f64 = 0.01;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SoundKind {
    Music,
    #[default]
    Effect,
}

/// Something that a search can find.
#[derive(Clone, Copy, Debug, Default)]
pub struct Candidate<'a> {
    /// Of a sound in the app.
    pub id: Option<&'a str>,
    pub title: &'a str,
    pub tags: &'a [String],
    pub category: &'a str,
    /// Words that find it and don't count for its place.
    pub extra: &'a str,
    pub is_public_domain: bool,
    pub seconds: Option<f64>,
}

/// Lower case letters and digits, with one space for everything between them.
fn plain(text: &str) -> String {
    let text = text::decomposed_to_plain(text);
    let mut plain = String::with_capacity(text.len());
    let letters = text
        .chars()
        .filter(|letter| !matches!(letter, '\u{300}'..='\u{36f}'));
    for letter in letters.flat_map(char::to_lowercase) {
        if letter.is_ascii_alphanumeric() {
            plain.push(letter);
        } else if !plain.is_empty() && !plain.ends_with(' ') {
            plain.push(' ');
        }
    }
    plain.truncate(plain.trim_end().len());
    plain
}

/// A word with its runs of a letter as one: "faaahhh" and "fah" are the same.
fn squash(word: &str) -> String {
    let mut squashed = String::with_capacity(word.len());
    for letter in word.chars() {
        if !letter.is_ascii_lowercase() || !squashed.ends_with(letter) {
            squashed.push(letter);
        }
    }
    squashed
}

fn words(text: &str) -> Vec<String> {
    let plain = plain(text);
    let words = plain.split(' ').filter(|word| !word.is_empty());
    words.map(squash).collect()
}

/// The text as one word: "Sad-Trombone" and "saad trombone" agree.
fn run(text: &str) -> String {
    squash(&plain(text).replace(' ', ""))
}

/// A word of a search, with the others that mean the same.
#[derive(Debug)]
struct Group(Vec<Cow<'static, str>>);

impl Group {
    fn of(word: String) -> Self {
        let known = SYNONYMS.iter().find(|group| group.contains(&word.as_str()));
        Self(match known {
            Some(group) => group.iter().map(|word| Cow::Borrowed(*word)).collect(),
            None => vec![Cow::Owned(word)],
        })
    }

    fn first(&self) -> &str {
        self.0.first().map_or("", |word| word)
    }

    fn any(&self, is_there: impl Fn(&str) -> bool) -> bool {
        self.0.iter().any(|word| is_there(word))
    }
}

/// What a search asks for.
#[derive(Debug)]
pub struct Query {
    text: String,
    groups: Vec<Group>,
    pub alias: Option<&'static SoundAlias>,
}

impl Query {
    pub fn new(typed: &str) -> Self {
        let words_typed = typed.split(text::is_white_space);
        let words_typed: Vec<_> = words_typed.filter(|word| !word.is_empty()).collect();
        let text = words_typed.join(" ");
        Self {
            groups: words(&text).into_iter().map(Group::of).collect(),
            alias: alias_of(&text),
            text,
        }
    }

    /// What was typed, with one space between the words.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether it names nothing, so that everything answers it.
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    /// What to send to a search on the internet.
    pub fn online(&self) -> &str {
        self.alias.map_or(&self.text, |alias| alias.online)
    }

    /// Why what is found isn't the sound that was named.
    pub fn note(&self) -> Option<String> {
        let clip = self.alias.filter(|alias| alias.is_clip)?;
        Some(format!(
            "\"{}\" is a clip from a video, so it isn't free to use: these are free sound-alikes. \
             Add the clip from a folder of your own (Folders).",
            clip.name
        ))
    }

    /// Whether every word finds something in the sound, or the sound answers the name that was asked
    /// for.
    pub fn matches(&self, sound: &Candidate) -> bool {
        if self.is_empty() || self.is_answered_by(sound) {
            return true;
        }
        let mut found: HashSet<_> = words(sound.title).into_iter().collect();
        found.extend(sound.tags.iter().flat_map(|tag| words(tag)));
        found.extend(words(sound.category));
        found.extend(words(sound.extra));
        let starts = |word: &str| word.len() >= 3 && found.iter().any(|it| it.starts_with(word));
        self.groups
            .iter()
            .all(|group| group.any(|word| found.contains(word) || starts(word)))
    }

    fn is_answered_by(&self, sound: &Candidate) -> bool {
        self.place_among_bundled(sound).is_some()
    }

    /// Where a sound of the app stands among those that answer the name that was asked for.
    pub(super) fn place_among_bundled(&self, sound: &Candidate) -> Option<usize> {
        let id = sound.id?;
        self.alias?
            .bundled
            .iter()
            .position(|bundled| *bundled == id)
    }

    /// Whether a file's name holds the sound's name in one of its spellings.
    pub(super) fn is_named_in(&self, name: &str) -> bool {
        let name = run(name);
        let is_in = |spelling: &str| spelling.len() > 2 && name.contains(spelling);
        self.alias.is_some_and(|alias| {
            alias.variants.iter().any(|it| is_in(&run(it))) || is_in(&run(alias.name))
        })
    }

    /// How well a sound answers, 0 when it doesn't. The title counts most, then the tags and the
    /// category. A sound in the public domain and one of a fitting length come before others.
    pub fn score(&self, sound: &Candidate, kind: SoundKind) -> f64 {
        let title: HashSet<_> = words(sound.title).into_iter().collect();
        let mut tags: HashSet<_> = sound.tags.iter().flat_map(|tag| words(tag)).collect();
        tags.extend(words(sound.category));
        let mut found = 0.0;
        let mut missing = 0.0;
        for group in &self.groups {
            let first = group.first();
            let starts =
                |word: &String| word.len() > 3 && first.len() > 2 && word.starts_with(first);
            if title.contains(first) || title.iter().any(starts) {
                found += 3.0;
            } else if tags.contains(first) {
                found += 2.0;
            } else if group.any(|word| title.contains(word)) {
                found += 1.5;
            } else if group.any(|word| tags.contains(word)) {
                found += 1.0;
            } else {
                missing += 1.0;
            }
        }
        if let Some(alias) = self.alias {
            found += score_alias(alias, sound, &title, &tags);
        }
        if found == 0.0 {
            return 0.0;
        }
        let licence = if sound.is_public_domain {
            PUBLIC_DOMAIN
        } else {
            0.0
        };
        let length = sound.seconds.map_or(0.0, |seconds| kind.score(seconds));
        f64::max(found - missing * 2.0 + licence + length, LEAST_SCORE)
    }

    /// The sounds by their places in the list, best first. Equal ones keep their order, and those
    /// that don't answer at all come last.
    pub fn rank<'a>(
        &self,
        sounds: impl IntoIterator<Item = Candidate<'a>>,
        kind: SoundKind,
    ) -> Vec<usize> {
        let sounds = sounds.into_iter().enumerate();
        best_first(sounds.map(|(at, sound)| (at, self.score(&sound, kind))))
    }
}

pub(super) fn best_first(scored: impl Iterator<Item = (usize, f64)>) -> Vec<usize> {
    let mut scored: Vec<_> = scored.collect();
    scored.sort_by(|(_, one), (_, other)| other.total_cmp(one));
    scored.into_iter().map(|(at, _)| at).collect()
}

fn score_alias(
    alias: &SoundAlias,
    sound: &Candidate,
    title: &HashSet<String>,
    tags: &HashSet<String>,
) -> f64 {
    let name = run(sound.title);
    let spellings = [alias.name, alias.online].into_iter();
    let mut spellings = spellings.chain(alias.variants.iter().copied()).map(run);
    let is_known = |word: &String| title.contains(word) || tags.contains(word);
    let named = if spellings.any(|it| it.len() > 2 && name.contains(&it)) {
        4.0
    } else if words(alias.online).iter().all(is_known) {
        2.0
    } else {
        0.0
    };
    let tag = squash(alias.tag.split('-').next().unwrap_or_default());
    named + if tags.contains(&tag) { 1.0 } else { 0.0 }
}

impl SoundKind {
    fn score(self, seconds: f64) -> f64 {
        match self {
            Self::Effect if (0.15..=4.0).contains(&seconds) => 2.0,
            Self::Effect if seconds <= 10.0 => 1.0,
            Self::Effect if seconds > 30.0 => -2.0,
            Self::Music if seconds >= 60.0 => 1.0,
            Self::Music if seconds < 15.0 => -1.0,
            Self::Effect | Self::Music => 0.0,
        }
    }
}

/// The sound that a whole search names, whatever its spelling.
pub fn alias_of(query: &str) -> Option<&'static SoundAlias> {
    let asked = run(query);
    if asked.is_empty() {
        return None;
    }
    SOUND_ALIASES.iter().find(|alias| {
        alias.variants.iter().any(|variant| run(variant) == asked) || run(alias.name) == asked
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(query: &str) -> Option<&'static str> {
        alias_of(query).map(|alias| alias.id)
    }

    #[test]
    fn a_name_is_found_in_any_spelling() {
        let spellings: [(&str, &[&str]); 8] = [
            ("fahh", &["fahh", "Fahh", "FAAAH", "faah", "fahhhhh", "fah"]),
            ("boom", &["Dramatic-Boom", "boom meme", "draaamatic boooom"]),
            ("bong", &["dramatic bong", "deep bong"]),
            (
                "rimshot",
                &["ba dum tss", "badum tss", "Ba-dum tsss", "rimshot"],
            ),
            ("bruh", &["bruh", "bruhhh", "BRUH"]),
            ("trombone", &["sad trombone", "wah wah", "womp womp"]),
            ("airhorn", &["air horn", "airhorn", "airhorrrn"]),
            ("drumroll", &["drumroll", "drum roll"]),
        ];
        for (id, spellings) in spellings {
            for spelling in spellings {
                assert_eq!(named(spelling), Some(id), "{spelling}");
            }
        }
        for plain in ["whoosh", "boom", "click", "dramatic", "bong", ""] {
            assert_eq!(named(plain), None, "{plain}");
        }
    }

    #[test]
    fn a_clip_nobody_may_give_away_is_searched_for_as_what_it_sounds_like() {
        let clip = Query::new(" Faaahh ");
        assert_eq!(clip.online(), "frustrated yell");
        let note = clip.note().unwrap();
        assert!(note.contains("isn't free to use"), "{note}");
        assert_eq!(Query::new("bruh").note(), None);
        assert_eq!(Query::new("deep  whoosh").online(), "deep whoosh");
    }

    #[test]
    fn no_name_is_a_brand_or_a_person() {
        let banned = [
            "vine",
            "taco bell",
            "roblox",
            "owen wilson",
            "windows",
            "mlg",
        ];
        for alias in &SOUND_ALIASES {
            let names = [alias.name, alias.online].into_iter();
            for name in names.chain(alias.variants.iter().copied()) {
                let name = plain(name);
                assert!(!banned.iter().any(|banned| name.contains(banned)), "{name}");
            }
        }
    }

    #[test]
    fn a_match_comes_first_then_the_licence_and_the_length() {
        let sound = |title, tag: &str, is_public_domain, seconds| {
            (title, vec![tag.to_owned()], is_public_domain, seconds)
        };
        let sounds = [
            sound("Forest ambience", "nature", true, 120.0),
            sound("whoosh long take", "air", false, 45.0),
            sound("Fast whoosh", "whoosh", false, 0.8),
            sound("Fast whoosh", "whoosh", true, 0.8),
            sound("Swish", "swoosh", true, 1.0),
        ];
        let candidates = sounds
            .iter()
            .map(|(title, tags, is_public_domain, seconds)| Candidate {
                title,
                tags,
                is_public_domain: *is_public_domain,
                seconds: Some(*seconds),
                ..Candidate::default()
            });
        let ranked = Query::new("whoosh").rank(candidates, SoundKind::Effect);
        assert_eq!(ranked, [3, 2, 4, 1, 0]);
    }

    #[test]
    fn music_is_better_long() {
        let song = |seconds| Candidate {
            title: "Upbeat song",
            seconds: Some(seconds),
            ..Candidate::default()
        };
        let query = Query::new("upbeat");
        let score = |seconds| query.score(&song(seconds), SoundKind::Music);
        assert!(score(150.0) > score(8.0));
    }
}
