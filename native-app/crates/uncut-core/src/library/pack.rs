//! The sound effects that come with the app, all of them in the public domain.

use std::sync::LazyLock;

use serde_json::Value;
use uncut_compat::json;

use super::credits::{Credit, Licence, attribution_line, licence_url};
use super::search::{Candidate, Query, SoundKind, best_first};

/// A quick search: a word to show and what to search for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuickSearch {
    pub id: &'static str,
    pub name: &'static str,
    pub query: &'static str,
}

const fn quick(id: &'static str, name: &'static str, query: &'static str) -> QuickSearch {
    QuickSearch { id, name, query }
}

pub const MUSIC_GENRES: [QuickSearch; 8] = [
    quick("lofi", "Lo-fi", "lofi"),
    quick("ambient", "Ambient", "ambient"),
    quick("cinematic", "Cinematic", "cinematic"),
    quick("upbeat", "Upbeat", "upbeat"),
    quick("piano", "Piano", "piano"),
    quick("electronic", "Electronic", "electronic"),
    quick("acoustic", "Acoustic", "acoustic guitar"),
    quick("hiphop", "Hip hop", "hip hop"),
];

pub const EFFECT_CATEGORIES: [QuickSearch; 13] = [
    quick("whoosh", "Whoosh", "whoosh"),
    quick("transition", "Transitions", "swoosh transition"),
    quick("swipe", "Swipes", "swipe"),
    quick("ui", "UI clicks", "ui click"),
    quick("pop", "Pops", "pop"),
    quick("impact", "Impacts", "impact"),
    quick("riser", "Risers", "riser"),
    quick("notification", "Notifications", "notification"),
    quick("success", "Success", "success"),
    quick("glitch", "Glitch", "glitch"),
    quick("typing", "Typing", "keyboard typing"),
    quick("crowd", "Laughs and applause", "applause"),
    quick("meme", "Memes", "bass boom"),
];

/// A sound effect that comes with the app.
#[derive(Clone, Debug, PartialEq)]
pub struct BundledSound {
    pub id: String,
    pub file: String,
    pub title: String,
    pub category: String,
    pub tags: Vec<String>,
    pub seconds: f64,
    /// 0 to 100, for drawing it.
    pub peaks: Vec<u8>,
    pub author: String,
    pub provider: String,
    /// The page it came from.
    pub source: String,
}

static SOUNDS: LazyLock<Vec<BundledSound>> = LazyLock::new(|| {
    let list = include_str!("../../../../../assets/sfx/library.json");
    let list = json::parse(list).expect("the app's own list of sounds is JSON");
    let sounds = list["sounds"].as_array().into_iter().flatten();
    sounds.map(BundledSound::from_entry).collect()
});

pub fn bundled_sounds() -> &'static [BundledSound] {
    &SOUNDS
}

impl BundledSound {
    fn from_entry(entry: &Value) -> Self {
        let text = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
        let list = |key: &str| entry[key].as_array().into_iter().flatten();
        let tags = list("tags").filter_map(Value::as_str);
        let peaks = list("peaks").filter_map(Value::as_u64);
        Self {
            id: text("id"),
            file: text("file"),
            title: text("title"),
            category: text("category"),
            tags: tags.map(str::to_owned).collect(),
            seconds: entry["seconds"].as_f64().unwrap_or_default(),
            peaks: peaks.filter_map(|peak| peak.try_into().ok()).collect(),
            author: text("author"),
            provider: text("provider"),
            source: text("source"),
        }
    }

    pub fn named(id: &str) -> Option<&'static Self> {
        SOUNDS.iter().find(|sound| sound.id == id)
    }

    pub fn credit(&self) -> Credit {
        let version = "1.0";
        let licence_url = licence_url(Licence::Cc0, version);
        let attribution = attribution_line(
            &self.title,
            &self.author,
            Licence::Cc0,
            version,
            &licence_url,
        );
        Credit {
            module: super::BUNDLED_MODULE.to_owned(),
            library_id: format!("sfx:{}", self.id),
            title: self.title.clone(),
            creator: self.author.clone(),
            creator_url: None,
            landing_url: self.source.clone(),
            provider: Some(self.provider.clone()),
            licence: Licence::Cc0,
            licence_version: version.to_owned(),
            licence_url,
            attribution,
        }
    }

    fn candidate<'a>(&'a self, extra: &'a str) -> Candidate<'a> {
        Candidate {
            id: Some(&self.id),
            title: &self.title,
            tags: &self.tags,
            category: &self.category,
            extra,
            is_public_domain: true,
            seconds: Some(self.seconds),
        }
    }
}

/// The sounds of a category that answer a search, best first. All of it without words.
pub fn find_bundled(query: &str, category: Option<&str>) -> Vec<&'static BundledSound> {
    let query = Query::new(query);
    let is_wanted = |sound: &&BundledSound| category.is_none_or(|wanted| sound.category == wanted);
    let found = SOUNDS.iter().filter(is_wanted).filter(|sound| {
        let mut categories = EFFECT_CATEGORIES.iter();
        let category = categories.find(|category| category.id == sound.category);
        let category = category.map_or("", |category| category.name);
        let extra = format!("{} {category}", sound.author);
        query.matches(&sound.candidate(&extra))
    });
    let found: Vec<_> = found.collect();
    if query.is_empty() {
        return found;
    }
    let score = |sound: &BundledSound| {
        let sound = sound.candidate("");
        let place = query.place_among_bundled(&sound);
        let named = place.map_or(0.0, |place| 20.0 - 5.0 * place as f64);
        named + query.score(&sound, SoundKind::Effect)
    };
    let scored = found
        .iter()
        .enumerate()
        .map(|(at, sound)| (at, score(sound)));
    best_first(scored).into_iter().map(|at| found[at]).collect()
}

#[cfg(test)]
mod tests {
    use super::super::aliases::SOUND_ALIASES;
    use super::*;

    fn ids(query: &str, category: Option<&str>) -> Vec<&'static str> {
        let found = find_bundled(query, category).into_iter();
        found.map(|sound| sound.id.as_str()).collect()
    }

    #[test]
    fn every_name_is_answered_by_a_sound_of_the_app() {
        for alias in &SOUND_ALIASES {
            for id in alias.bundled {
                assert!(BundledSound::named(id).is_some(), "{}: {id}", alias.id);
            }
        }
    }

    #[test]
    fn other_words_and_spellings_find_a_sound() {
        for (query, id) in [
            ("swoosh", "whoosh-deep"),
            ("woooosh", "whoosh-little"),
            ("keyboard", "typing-mechanical"),
            ("tap", "ui-click"),
            ("sucess", "success-chord"),
        ] {
            assert!(ids(query, None).contains(&id), "{query}");
        }
        assert_eq!(ids("zzqx", None), [""; 0]);
    }

    #[test]
    fn a_name_brings_the_sounds_that_answer_it_first() {
        assert_eq!(
            ids("fahh", None)[..2],
            ["exaggerated-shout", "frustrated-yell"]
        );
        for (query, id) in [
            ("dramatic boom", "dramatic-boom"),
            ("dramatic bong", "deep-bong"),
            ("ba dum tss", "rimshot"),
            ("ka-ching", "cash-register"),
        ] {
            assert_eq!(ids(query, None)[0], id, "{query}");
        }
        assert_eq!(ids("trombone", None), ["sad-trombone", "womp-womp"]);
    }

    #[test]
    fn a_category_narrows_and_keeps_the_order_of_the_pack() {
        let typing = ids("", Some("typing"));
        assert!(typing.len() >= 3);
        let all = bundled_sounds().iter();
        let all = all.filter(|sound| sound.category == "typing");
        assert_eq!(
            typing,
            all.map(|sound| sound.id.as_str()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn every_sound_is_in_the_public_domain_and_there() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../assets/sfx/");
        let list = include_str!("../../../../../assets/sfx/library.json");
        let list = json::parse(list).unwrap();
        for entry in list["sounds"].as_array().unwrap() {
            let sound = BundledSound::from_entry(entry);
            assert_eq!(entry["license"], "CC0-1.0", "{}", sound.id);
            let file = std::fs::metadata(format!("{folder}{}", sound.file)).unwrap();
            assert_eq!(entry["bytes"], file.len(), "{}", sound.id);
            assert_eq!(sound.peaks.len(), 48, "{}", sound.id);
            let is_known = |category: &QuickSearch| category.id == sound.category;
            assert!(EFFECT_CATEGORIES.iter().any(is_known), "{}", sound.id);
        }
        assert!(bundled_sounds().len() >= 100);
    }
}
