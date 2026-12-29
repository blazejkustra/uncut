//! What Openverse and Freesound are asked, and what their answers mean.

use std::sync::LazyLock;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use regex::Regex;
use serde_json::Value;
use uncut_compat::number::{round, to_text};
use uncut_compat::text::{first_units, trim};
use uncut_core::library::{Licence, attribution_line, licence_url};
use uncut_media::remote::Reach;
use uncut_protocol::{LibraryHit, LibraryKind, LibraryLength, LibraryLicence, LibrarySource};
use url::Url;
use url::form_urlencoded::Serializer;

pub const PAGE_SIZE: usize = 20;
const MOST_TAGS: usize = 12;
const FREESOUND_FIELDS: &str = "id,name,username,license,duration,previews,tags,url,type";

/// What `encodeURIComponent` leaves as it is.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// One page of a search, with the words as they are sent.
#[derive(Clone, Debug)]
pub struct Page {
    pub kind: LibraryKind,
    pub query: String,
    pub licence: Option<LibraryLicence>,
    pub length: Option<LibraryLength>,
    pub is_songs: bool,
    pub number: u32,
}

/// A sound that may be used, and where its file is.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub hit: LibraryHit,
    pub file_url: String,
}

/// Where the sources are, and which addresses their answers may name.
#[derive(Clone, Debug)]
pub struct Sources {
    pub openverse: String,
    pub freesound: String,
    pub reach: Reach,
}

pub fn name_of(source: LibrarySource) -> &'static str {
    match source {
        LibrarySource::Openverse => "Openverse",
        LibrarySource::Freesound => "Freesound",
    }
}

pub fn word_of(source: LibrarySource) -> &'static str {
    match source {
        LibrarySource::Openverse => "openverse",
        LibrarySource::Freesound => "freesound",
    }
}

/// `openverse:<id>` or `freesound:<id>`, in parts.
pub fn parse_id(text: &str) -> Option<(LibrarySource, &str)> {
    let (source, id) = text.split_once(':')?;
    let sources = [LibrarySource::Openverse, LibrarySource::Freesound];
    let source = sources.into_iter().find(|it| word_of(*it) == source)?;
    is_id(id).then_some((source, id))
}

fn is_id(text: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
    (1..=64).contains(&text.len()) && text.bytes().all(is_plain)
}

impl Sources {
    pub fn page_url(&self, source: LibrarySource, page: &Page, tag: Option<&str>) -> String {
        match source {
            LibrarySource::Openverse => self.openverse_page(page),
            LibrarySource::Freesound => self.freesound_page(page, tag),
        }
    }

    /// Where one sound is asked for.
    pub fn sound_url(&self, source: LibrarySource, id: &str) -> String {
        match source {
            LibrarySource::Openverse => format!("{}/v1/audio/{id}/", self.openverse),
            LibrarySource::Freesound => {
                let fields = form(&[("fields", FREESOUND_FIELDS)]);
                format!("{}/apiv2/sounds/{id}/?{fields}", self.freesound)
            }
        }
    }

    /// Only sounds that may be changed and used commercially, without Wikimedia's spoken words.
    fn openverse_page(&self, page: &Page) -> String {
        let licence = match page.licence {
            Some(LibraryLicence::Cc0) => "cc0",
            _ => "cc0,by",
        };
        let number = page.number.to_string();
        let size = PAGE_SIZE.to_string();
        let mut asked = vec![
            ("q", trim(&page.query)),
            ("license", licence),
            ("license_type", "commercial,modification"),
            ("excluded_source", "wikimedia_audio"),
            ("mature", "false"),
            ("page_size", &size),
            ("page", &number),
        ];
        if page.kind == LibraryKind::Music && page.is_songs {
            asked.push(("category", "music"));
        }
        if let Some(length) = page.length {
            asked.push((
                "length",
                match length {
                    LibraryLength::Short => "shortest",
                    LibraryLength::Medium => "short",
                    LibraryLength::Long => "medium,long",
                },
            ));
        }
        format!("{}/v1/audio/?{}", self.openverse, form(&asked))
    }

    fn freesound_page(&self, page: &Page, tag: Option<&str>) -> String {
        let licence = match page.licence {
            Some(LibraryLicence::Cc0) => "license:\"Creative Commons 0\"",
            _ => "(license:\"Creative Commons 0\" OR license:\"Attribution\")",
        };
        let mut filters = vec![licence.to_owned()];
        filters.extend(tag.map(|tag| format!("tag:{tag}")));
        filters.extend(page.length.map(|length| {
            match length {
                LibraryLength::Short => "duration:[0 TO 30]",
                LibraryLength::Medium => "duration:[30 TO 120]",
                LibraryLength::Long => "duration:[120 TO *]",
            }
            .to_owned()
        }));
        if page.kind == LibraryKind::Music && page.is_songs {
            filters.push("tag:music".to_owned());
        }
        let asked = form(&[
            ("query", trim(&page.query)),
            ("filter", &filters.join(" ")),
            ("fields", FREESOUND_FIELDS),
            ("page_size", &PAGE_SIZE.to_string()),
            ("page", &page.number.to_string()),
        ]);
        format!("{}/apiv2/search/text/?{asked}", self.freesound)
    }

    /// Nothing for a sound without a clear licence that Uncut offers, or without a file.
    pub fn read(&self, source: LibrarySource, sound: &Value) -> Option<Found> {
        match source {
            LibrarySource::Openverse => self.read_openverse(sound),
            LibrarySource::Freesound => self.read_freesound(sound),
        }
    }

    fn read_openverse(&self, sound: &Value) -> Option<Found> {
        let licence = Licence::parse(sound["license"].as_str()?)?;
        let file_url = self.fetchable(&sound["url"])?;
        let id = Some(text(&sound["id"], 64)).filter(|id| is_id(id))?;
        let landing_url = self.fetchable(&sound["foreign_landing_url"])?;
        let version = or(
            text(&sound["license_version"], 10),
            match licence {
                Licence::Cc0 => "1.0",
                Licence::By => "4.0",
            },
        );
        let title = or(text(&sound["title"], 200), "Untitled");
        let creator = or(text(&sound["creator"], 120), "Unknown");
        let terms = self.fetchable(&sound["license_url"]);
        let terms = terms.unwrap_or_else(|| licence_url(licence, &version));
        let attribution = text(&sound["attribution"], 600);
        let attribution = or(
            attribution,
            &attribution_line(&title, &creator, licence, &version, &terms),
        );
        let provider = text(&sound["provider"], 40);
        let filetype = text(&sound["filetype"], 8).to_lowercase();
        let hit = LibraryHit {
            source: LibrarySource::Openverse,
            id,
            title,
            creator,
            creator_url: self.fetchable(&sound["creator_url"]),
            landing_url,
            provider: Some(provider).filter(|provider| !provider.is_empty()),
            licence: shown(licence),
            licence_version: version,
            licence_url: terms,
            attribution,
            seconds: seconds(&sound["duration"], 1000.0),
            tags: tags(&sound["tags"], |tag| &tag["name"]),
            filetype: Some(filetype).filter(|it| is_filetype(it)),
        };
        Some(Found { hit, file_url })
    }

    fn read_freesound(&self, sound: &Value) -> Option<Found> {
        let (licence, version) = freesound_licence(sound["license"].as_str()?)?;
        let previews = &sound["previews"];
        let file_url = self
            .fetchable(&previews["preview-hq-mp3"])
            .or_else(|| self.fetchable(&previews["preview-lq-mp3"]))?;
        let id = sound["id"].as_f64().filter(|id| id.fract() == 0.0)?;
        let landing_url = self.fetchable(&sound["url"])?;
        let title = or(text(&sound["name"], 200), "Untitled");
        let creator = or(text(&sound["username"], 120), "Unknown");
        let terms = licence_url(licence, &version);
        let creator_page = utf8_percent_encode(&creator, COMPONENT);
        let hit = LibraryHit {
            source: LibrarySource::Freesound,
            id: Some(to_text(id)).filter(|id| is_id(id))?,
            creator_url: Some(format!("https://freesound.org/people/{creator_page}/")),
            landing_url,
            provider: Some("freesound".to_owned()),
            licence: shown(licence),
            attribution: attribution_line(&title, &creator, licence, &version, &terms),
            licence_version: version,
            licence_url: terms,
            title,
            creator,
            seconds: seconds(&sound["duration"], 1.0),
            tags: tags(&sound["tags"], |tag| tag),
            filetype: Some("mp3".to_owned()),
        };
        Some(Found { hit, file_url })
    }

    /// https only. A server on this computer may go without in tests.
    fn fetchable(&self, address: &Value) -> Option<String> {
        let url = Url::parse(address.as_str()?).ok()?;
        let is_here = matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"));
        let is_of_a_test = url.scheme() == "http" && is_here && self.reach != Reach::Public;
        (url.scheme() == "https" || is_of_a_test).then(|| url.into())
    }
}

/// CC0 or CC BY of some version. Nothing for those that forbid commercial use or changes.
fn freesound_licence(url: &str) -> Option<(Licence, String)> {
    static BY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"creativecommons\.org/licenses/by/([0-9]\.[0-9])").unwrap());
    if url.contains("creativecommons.org/publicdomain/zero/1.0") {
        return Some((Licence::Cc0, "1.0".to_owned()));
    }
    let version = BY.captures(url)?;
    Some((Licence::By, version[1].to_owned()))
}

fn shown(licence: Licence) -> LibraryLicence {
    match licence {
        Licence::Cc0 => LibraryLicence::Cc0,
        Licence::By => LibraryLicence::By,
    }
}

fn form(fields: &[(&str, &str)]) -> String {
    Serializer::new(String::new()).extend_pairs(fields).finish()
}

fn or(text: String, other: &str) -> String {
    if text.is_empty() {
        other.to_owned()
    } else {
        text
    }
}

/// On one line and not too long. Empty for something else than a text.
fn text(value: &Value, most: usize) -> String {
    let mut line = String::new();
    let mut is_after_control = false;
    for character in value.as_str().unwrap_or_default().chars() {
        let is_control = character < ' ';
        if !is_control {
            line.push(character);
        } else if !is_after_control {
            line.push(' ');
        }
        is_after_control = is_control;
    }
    first_units(trim(&line), most)
}

fn seconds(value: &Value, per_second: f64) -> Option<f64> {
    let length = value.as_f64().filter(|length| *length > 0.0)?;
    Some(round(length / per_second * 100.0) / 100.0)
}

fn tags(value: &Value, name: impl Fn(&Value) -> &Value) -> Vec<String> {
    let tags = value.as_array().into_iter().flatten();
    let tags = tags.map(|tag| text(name(tag), 40));
    tags.filter(|tag| !tag.is_empty()).take(MOST_TAGS).collect()
}

fn is_filetype(text: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    (2..=5).contains(&text.len()) && text.bytes().all(is_plain)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sources() -> Sources {
        Sources {
            openverse: "https://api.openverse.org".into(),
            freesound: "https://freesound.org".into(),
            reach: Reach::Public,
        }
    }

    fn whoosh(changed: Value) -> Value {
        let mut sound = json!({
            "id": "eab8a6e2-0ac8-4615-9e0d-ebde30523783",
            "title": "Deep Whoosh #1",
            "foreign_landing_url": "https://freesound.org/people/Kinoton/sounds/351256",
            "url": "https://cdn.example.com/files/whoosh.mp3",
            "creator": "Kinoton",
            "creator_url": "https://freesound.org/people/Kinoton",
            "license": "cc0",
            "license_version": "1.0",
            "license_url": "https://creativecommons.org/publicdomain/zero/1.0/",
            "provider": "freesound",
            "filetype": "mp3",
            "duration": 3155,
            "tags": [{ "name": "whoosh" }, { "name": "swoosh" }],
            "attribution": "\"Deep Whoosh #1\" by Kinoton is marked with CC0 1.0.",
        });
        for (key, value) in changed.as_object().unwrap() {
            sound[key] = value.clone();
        }
        sound
    }

    fn openverse(changed: Value) -> Option<Found> {
        sources().read(LibrarySource::Openverse, &whoosh(changed))
    }

    fn bruh(changed: Value) -> Option<Found> {
        let mut sound = json!({
            "id": 534387,
            "name": "Bruh Sound Effect #1",
            "username": "Autellaem",
            "license": "http://creativecommons.org/publicdomain/zero/1.0/",
            "duration": 0.72,
            "previews": { "preview-hq-mp3": "https://cdn.freesound.org/534387-hq.mp3" },
            "tags": ["bruh"],
            "url": "https://freesound.org/people/Autellaem/sounds/534387/",
        });
        for (key, value) in changed.as_object().unwrap() {
            sound[key] = value.clone();
        }
        sources().read(LibrarySource::Freesound, &sound)
    }

    fn page(kind: LibraryKind, query: &str) -> Page {
        Page {
            kind,
            query: query.into(),
            licence: None,
            length: None,
            is_songs: false,
            number: 1,
        }
    }

    fn asked(source: LibrarySource, page: &Page, tag: Option<&str>) -> Vec<(String, String)> {
        let url = Url::parse(&sources().page_url(source, page, tag)).unwrap();
        url.query_pairs().into_owned().collect()
    }

    fn field<'a>(asked: &'a [(String, String)], name: &str) -> Option<&'a str> {
        let mut asked = asked.iter();
        let field = asked.find(|(key, _)| key == name)?;
        Some(&field.1)
    }

    #[test]
    fn openverse_is_asked_only_for_free_sounds() {
        let plain = asked(
            LibrarySource::Openverse,
            &page(LibraryKind::Sfx, " whoosh "),
            None,
        );
        assert_eq!(field(&plain, "q"), Some("whoosh"));
        assert_eq!(field(&plain, "license"), Some("cc0,by"));
        let types = field(&plain, "license_type");
        assert_eq!(types, Some("commercial,modification"));
        assert_eq!(field(&plain, "excluded_source"), Some("wikimedia_audio"));
        assert_eq!(field(&plain, "mature"), Some("false"));
        assert_eq!(field(&plain, "category"), None);
        let songs = Page {
            is_songs: true,
            licence: Some(LibraryLicence::Cc0),
            length: Some(LibraryLength::Long),
            number: 3,
            ..page(LibraryKind::Music, "lofi")
        };
        let songs = asked(LibrarySource::Openverse, &songs, None);
        assert_eq!(field(&songs, "category"), Some("music"));
        assert_eq!(field(&songs, "license"), Some("cc0"));
        assert_eq!(field(&songs, "length"), Some("medium,long"));
        assert_eq!(field(&songs, "page"), Some("3"));
    }

    #[test]
    fn freesound_is_asked_with_filters_and_no_key() {
        let short = Page {
            length: Some(LibraryLength::Short),
            ..page(LibraryKind::Sfx, "bruh")
        };
        let short = asked(LibrarySource::Freesound, &short, None);
        let filter =
            "(license:\"Creative Commons 0\" OR license:\"Attribution\") duration:[0 TO 30]";
        assert_eq!(field(&short, "filter"), Some(filter));
        assert_eq!(field(&short, "token"), None);
        let songs = Page {
            is_songs: true,
            licence: Some(LibraryLicence::Cc0),
            ..page(LibraryKind::Music, "boom")
        };
        let songs = asked(LibrarySource::Freesound, &songs, Some("boom"));
        let filter = "license:\"Creative Commons 0\" tag:boom tag:music";
        assert_eq!(field(&songs, "filter"), Some(filter));
    }

    #[test]
    fn a_sound_without_a_clear_free_licence_is_dropped() {
        for licence in ["by-nc", "by-nd", "by-sa", "sampling+", "CC0", "", "pdm"] {
            assert_eq!(openverse(json!({ "license": licence })), None, "{licence}");
        }
        for licence in [json!(null), json!(1), json!(["cc0"])] {
            assert_eq!(openverse(json!({ "license": licence })), None);
        }
        for licence in [
            "https://creativecommons.org/licenses/by-nc/4.0/",
            "http://creativecommons.org/licenses/sampling+/1.0/",
            "https://creativecommons.org/licenses/by/",
            "Attribution",
            "",
        ] {
            assert_eq!(bruh(json!({ "license": licence })), None, "{licence}");
        }
    }

    #[test]
    fn a_sound_without_a_safe_address_is_dropped() {
        for url in [
            "http://cdn.example.com/a.mp3",
            "http://127.0.0.1/a.mp3",
            "file:///etc/passwd",
            "ftp://example.com/a.mp3",
            "a.mp3",
            "",
        ] {
            assert_eq!(openverse(json!({ "url": url })), None, "{url}");
            let landing = json!({ "foreign_landing_url": url });
            assert_eq!(openverse(landing), None, "{url}");
            let previews = json!({ "previews": { "preview-hq-mp3": url } });
            assert_eq!(bruh(previews), None, "{url}");
        }
        for id in ["../../x", "", "a b", "x/y"] {
            assert_eq!(openverse(json!({ "id": id })), None, "{id}");
        }
    }

    #[test]
    fn a_sound_of_openverse_keeps_its_credits() {
        let found = openverse(json!({})).unwrap();
        assert_eq!(found.file_url, "https://cdn.example.com/files/whoosh.mp3");
        let hit = serde_json::to_value(found.hit).unwrap();
        let expected = json!({
            "source": "openverse",
            "id": "eab8a6e2-0ac8-4615-9e0d-ebde30523783",
            "title": "Deep Whoosh #1",
            "creator": "Kinoton",
            "creatorUrl": "https://freesound.org/people/Kinoton",
            "landingUrl": "https://freesound.org/people/Kinoton/sounds/351256",
            "provider": "freesound",
            "license": "cc0",
            "licenseVersion": "1.0",
            "licenseUrl": "https://creativecommons.org/publicdomain/zero/1.0/",
            "attribution": "\"Deep Whoosh #1\" by Kinoton is marked with CC0 1.0.",
            "seconds": 3.16,
            "tags": ["whoosh", "swoosh"],
            "filetype": "mp3",
        });
        assert_eq!(hit, expected);
    }

    #[test]
    fn a_missing_credit_line_is_written() {
        let by = openverse(json!({
            "license": "by", "license_version": "4.0", "attribution": "",
            "license_url": "https://creativecommons.org/licenses/by/4.0/",
        }));
        assert_eq!(
            by.unwrap().hit.attribution,
            "\"Deep Whoosh #1\" by Kinoton is licensed under CC BY 4.0. To view the terms, visit \
             https://creativecommons.org/licenses/by/4.0/"
        );
    }

    #[test]
    fn a_sound_of_freesound_keeps_its_credits() {
        let found = bruh(json!({ "username": "a b/ü" })).unwrap();
        assert_eq!(found.hit.id, "534387");
        assert_eq!(found.file_url, "https://cdn.freesound.org/534387-hq.mp3");
        let page = "https://freesound.org/people/a%20b%2F%C3%BC/";
        assert_eq!(found.hit.creator_url.as_deref(), Some(page));
        let by = json!({ "license": "https://creativecommons.org/licenses/by/3.0/" });
        let by = bruh(by).unwrap().hit;
        assert_eq!(by.licence, LibraryLicence::By);
        assert_eq!(by.licence_version, "3.0");
    }

    #[test]
    fn long_and_broken_texts_are_cut_and_put_on_one_line() {
        let title = format!("a\r\n\u{0}b{}", "é".repeat(400));
        let found = openverse(json!({ "title": title })).unwrap();
        assert_eq!(found.hit.title, format!("a b{}", "é".repeat(197)));
        let tags: Vec<_> = (0..40)
            .map(|it| json!({ "name": it.to_string() }))
            .collect();
        let found = openverse(json!({ "tags": tags })).unwrap();
        assert_eq!(found.hit.tags.len(), MOST_TAGS);
    }

    #[test]
    fn ids_name_a_source() {
        assert_eq!(
            parse_id("openverse:a-1"),
            Some((LibrarySource::Openverse, "a-1"))
        );
        for id in [
            "nope:1",
            "openverse:",
            "openverse:../x",
            "openverse",
            "sfx:a",
        ] {
            assert_eq!(parse_id(id), None, "{id}");
        }
    }
}
