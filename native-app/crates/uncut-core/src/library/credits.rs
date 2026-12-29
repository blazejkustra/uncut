//! Who made the sounds of a project, and what their licences ask for.

use std::collections::HashSet;
use std::fmt::Write as _;

use serde_json::Value;
use uncut_model::{Media, Object, Project};

/// The licences of what the library offers. Both allow changes and commercial use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Licence {
    Cc0,
    By,
}

impl Licence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cc0 => "cc0",
            Self::By => "by",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Cc0, Self::By]
            .into_iter()
            .find(|licence| licence.as_str() == text)
    }
}

pub fn licence_url(licence: Licence, version: &str) -> String {
    match licence {
        Licence::Cc0 => "https://creativecommons.org/publicdomain/zero/1.0/".to_owned(),
        Licence::By => format!("https://creativecommons.org/licenses/by/{version}/"),
    }
}

/// The line that CC BY asks for, in Openverse's words.
pub fn attribution_line(
    title: &str,
    creator: &str,
    licence: Licence,
    version: &str,
    url: &str,
) -> String {
    let terms = match licence {
        Licence::Cc0 => "is marked with CC0",
        Licence::By => "is licensed under CC BY",
    };
    format!("\"{title}\" by {creator} {terms} {version}. To view the terms, visit {url}")
}

/// Where a sound of the project came from, as its media keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credit {
    pub module: String,
    pub library_id: String,
    pub title: String,
    pub creator: String,
    pub creator_url: Option<String>,
    pub landing_url: String,
    pub provider: Option<String>,
    pub licence: Licence,
    pub licence_version: String,
    pub licence_url: String,
    pub attribution: String,
}

impl Credit {
    /// None for a media with no licence that asks for a credit.
    pub fn of(media: &Media) -> Option<Self> {
        let source = media.source.as_ref()?;
        if !source.module.starts_with("library.") {
            return None;
        }
        let text = |key: &str| source.extra.get(key).and_then(Value::as_str);
        let owned = |key: &str| text(key).unwrap_or_default().to_owned();
        Some(Self {
            module: source.module.clone(),
            library_id: owned("libraryId"),
            title: text("title")?.to_owned(),
            creator: owned("creator"),
            creator_url: text("creatorUrl").map(str::to_owned),
            landing_url: owned("landingUrl"),
            provider: text("provider").map(str::to_owned),
            licence: Licence::parse(text("license")?)?,
            licence_version: owned("licenseVersion"),
            licence_url: owned("licenseUrl"),
            attribution: owned("attribution"),
        })
    }

    /// The `source` of a media.
    pub fn to_source(&self) -> Object {
        let mut source = Object::new();
        let mut set = |key: &str, value: &str| {
            source.insert(key.to_owned(), value.into());
        };
        set("module", &self.module);
        set("libraryId", &self.library_id);
        set("title", &self.title);
        set("creator", &self.creator);
        if let Some(url) = &self.creator_url {
            set("creatorUrl", url);
        }
        set("landingUrl", &self.landing_url);
        if let Some(provider) = &self.provider {
            set("provider", provider);
        }
        set("license", self.licence.as_str());
        set("licenseVersion", &self.licence_version);
        set("licenseUrl", &self.licence_url);
        set("attribution", &self.attribution);
        source
    }
}

/// Each sound once, in the order the media have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Credits {
    /// Those that have to be named.
    pub attribution: Vec<Credit>,
    /// Named out of thanks.
    pub public_domain: Vec<Credit>,
    /// Openverse asks to be named too.
    pub is_from_openverse: bool,
}

impl Credits {
    pub fn of(project: &Project) -> Self {
        let mut credits = Self::default();
        let mut seen = HashSet::new();
        for credit in project.media.iter().filter_map(|media| Credit::of(media)) {
            if !seen.insert(credit.library_id.clone()) {
                continue;
            }
            credits.is_from_openverse |= credit.module == super::OPENVERSE_MODULE;
            match credit.licence {
                Licence::By => credits.attribution.push(credit),
                Licence::Cc0 => credits.public_domain.push(credit),
            }
        }
        credits
    }

    pub fn is_empty(&self) -> bool {
        self.attribution.is_empty() && self.public_domain.is_empty()
    }

    /// For the description of the video. Empty when no sound came from the library.
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        if self.is_empty() {
            return text;
        }
        if !self.attribution.is_empty() {
            text.push_str("Music and sound\n");
        }
        for credit in &self.attribution {
            let (version, url) = (&credit.licence_version, &credit.licence_url);
            let named = named(credit);
            let _ = writeln!(text, "{named}, licensed under CC BY {version} ({url})");
        }
        if !self.public_domain.is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str("Public domain (CC0)\n");
        }
        for credit in &self.public_domain {
            let _ = writeln!(text, "{}", named(credit));
        }
        if self.is_from_openverse {
            text.push_str("\nFound with Openverse (openverse.org)\n");
        }
        text
    }
}

fn named(credit: &Credit) -> String {
    let Credit {
        title,
        creator,
        landing_url,
        ..
    } = credit;
    format!("\"{title}\" by {creator} ({landing_url})")
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField;

    use super::super::BundledSound;
    use super::*;

    fn project(media: Value) -> Project {
        Project::from_value(json!({
            "format": "uncut/0", "name": "Launch",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": media, "tracks": [],
        }))
        .unwrap()
    }

    fn song(id: &str) -> Value {
        json!({
            "id": id, "kind": "audio", "name": "Ambient Dance", "path": format!("media/{id}.mp3"),
            "source": {
                "module": "library.openverse", "libraryId": "openverse:b1",
                "title": "Ambient Dance", "creator": "Some Artist",
                "landingUrl": "https://www.jamendo.com/track/1", "provider": "jamendo",
                "license": "by", "licenseVersion": "3.0",
                "licenseUrl": "https://creativecommons.org/licenses/by/3.0/",
                "attribution": "\"Ambient Dance\" by Some Artist is licensed under CC BY 3.0.",
            },
        })
    }

    #[test]
    fn a_credit_goes_into_the_project_and_comes_back() {
        let sound = BundledSound::named("impact-boom").unwrap();
        let project = project(json!([{
            "id": "m-boom", "kind": "audio", "name": "Boom", "path": "media/impact-boom.m4a",
            "source": sound.credit().to_source(),
        }]));
        assert_eq!(Credit::of(&project.media[0]), Some(sound.credit()));
    }

    #[test]
    fn each_sound_is_named_once_and_openverse_too() {
        let boom = BundledSound::named("impact-boom").unwrap().credit();
        let boom = json!({
            "id": "m-boom", "kind": "audio", "name": "Boom", "path": "media/impact-boom.m4a",
            "source": boom.to_source(),
        });
        let camera = json!({ "id": "cam", "kind": "video", "name": "cam.mp4", "path": "/cam.mp4" });
        let project = project(json!([song("a"), song("b"), boom, camera]));
        let expected = "Music and sound\n\
            \"Ambient Dance\" by Some Artist (https://www.jamendo.com/track/1), licensed under CC BY 3.0 (https://creativecommons.org/licenses/by/3.0/)\n\
            \n\
            Public domain (CC0)\n\
            \"Boom impact\" by XHALE303 (https://freesound.org/people/XHALE303/sounds/535592/)\n\
            \n\
            Found with Openverse (openverse.org)\n";
        assert_eq!(Credits::of(&project).to_text(), expected);
    }

    #[test]
    fn a_sound_of_the_users_own_needs_no_credit() {
        let own = json!([{
            "id": "m-own", "kind": "audio", "name": "Own", "path": "media/own.wav",
            "source": { "module": "library.folder", "libraryId": "folder:1", "title": "Own" },
        }]);
        assert_eq!(Credits::of(&project(own)).to_text(), "");
    }
}
