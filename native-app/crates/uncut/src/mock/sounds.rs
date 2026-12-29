//! A sound library in memory. Words choose what a search answers: "limit", "offline", "nothing" and
//! "misspelt" make it go another way.

use jiff::{Timestamp, ToSpan as _};
use uncut_core::library::{BundledSound, Credit, Licence, attribution_line, licence_url};
use uncut_protocol::{
    AddedSound, FolderSound, LibraryHit, LibraryLicence, LibraryLimit, LibraryResult,
    LibrarySearch, LibrarySource, LibraryState, LimitScope, Payload, Refusal, SoundFolder,
    WhichSound,
};

use super::client::typed;

const SECONDS: f64 = 95.0;
const TITLES: [&str; 7] = [
    "Harbour Lights",
    "Paper Boats",
    "Slow Morning",
    "A broken tape",
    "Second Street",
    "Kitchen Radio",
    "The Long Way Home Through the Valley in October",
];

fn hit(number: usize, title: &str) -> LibraryHit {
    let licence = match number % 2 {
        0 => Licence::By,
        _ => Licence::Cc0,
    };
    let version = "4.0";
    let url = licence_url(licence, version);
    let id = match title.contains("broken") {
        true => format!("broken-{number}"),
        false => format!("song-{number}"),
    };
    LibraryHit {
        source: LibrarySource::Openverse,
        landing_url: format!("https://example.com/{id}"),
        id,
        title: title.to_string(),
        creator: "Example Artist".to_string(),
        creator_url: None,
        provider: Some("jamendo".to_string()),
        licence: match licence {
            Licence::By => LibraryLicence::By,
            Licence::Cc0 => LibraryLicence::Cc0,
        },
        licence_version: version.to_string(),
        attribution: attribution_line(title, "Example Artist", licence, version, &url),
        licence_url: url,
        seconds: Some(SECONDS + number as f64 * 7.0),
        tags: Vec::new(),
        filetype: Some("mp3".to_string()),
    }
}

fn search(asked: &LibrarySearch) -> Result<LibraryResult, Refusal> {
    let page = asked.page.unwrap_or(1.0);
    let words = asked.query.as_str();
    if words.contains("offline") {
        let problem = "Openverse can't be reached. Check the connection, then try again.";
        return Err(Refusal::new("network", problem));
    }
    let is_limited = words.contains("limit");
    let first = (page as usize - 1) * TITLES.len();
    let titles = TITLES.iter().enumerate();
    let hits = titles.map(|(place, title)| hit(first + place, title));
    let is_empty = is_limited || words.contains("nothing");
    let until = Timestamp::now() + 4.seconds();
    Ok(LibraryResult {
        hits: hits.filter(|_| !is_empty).collect(),
        total: 14.0,
        page,
        pages: if is_empty { 1.0 } else { 2.0 },
        source: LibrarySource::Openverse,
        cached: false,
        limit: is_limited.then(|| LibraryLimit {
            scope: LimitScope::Minute,
            until: until.to_string(),
        }),
        left: None,
        searched: words.contains("misspelt").then(|| "spelt".to_string()),
        alias: None,
        note: None,
    })
}

fn folder() -> SoundFolder {
    let sound = |name: &str| FolderSound {
        id: name.to_string(),
        folder: "samples".to_string(),
        name: name.to_string(),
        rel: format!("doors/{name}.wav"),
        ext: "wav".to_string(),
        bytes: 400_000,
    };
    SoundFolder {
        id: "samples".to_string(),
        path: "/Users/you/Samples".to_string(),
        name: "Samples".to_string(),
        sounds: ["Creak", "Slam", "Knock"].map(sound).into(),
        missing: None,
        truncated: None,
        system: None,
        skipped: None,
    }
}

fn add(id: &str) -> Result<AddedSound, Refusal> {
    let bundled = id.strip_prefix("sfx:").and_then(BundledSound::named);
    let (name, seconds, credit) = match bundled {
        Some(sound) => (sound.title.clone(), sound.seconds, sound.credit()),
        None => {
            let number = id.rsplit('-').next().and_then(|end| end.parse().ok());
            let number: usize = number.ok_or_else(|| Refusal::new("bad-request", "No sound."))?;
            let hit = hit(number, TITLES[number % TITLES.len()]);
            (hit.title.clone(), hit.seconds.unwrap_or(1.0), credit(&hit))
        }
    };
    Ok(AddedSound {
        path: format!("media/{}.mp3", name.to_lowercase().replace(' ', "-")),
        seconds,
        name,
        source: credit.to_source(),
    })
}

fn credit(hit: &LibraryHit) -> Credit {
    Credit {
        module: "library.openverse".to_string(),
        library_id: format!("openverse:{}", hit.id),
        title: hit.title.clone(),
        creator: hit.creator.clone(),
        creator_url: None,
        landing_url: hit.landing_url.clone(),
        provider: hit.provider.clone(),
        licence: match hit.licence {
            LibraryLicence::By => Licence::By,
            LibraryLicence::Cc0 => Licence::Cc0,
        },
        licence_version: hit.licence_version.clone(),
        licence_url: hit.licence_url.clone(),
        attribution: hit.attribution.clone(),
    }
}

pub fn answer(name: &str, input: Payload) -> Result<Payload, Refusal> {
    match name {
        "library.search" => Ok(Box::new(search(&*typed(input)?)?)),
        "library.state" => Ok(Box::new(LibraryState {
            sources: vec![LibrarySource::Openverse],
            limit: None,
        })),
        "library.add" => {
            let asked = typed::<WhichSound>(input)?;
            Ok(Box::new(add(&asked.id)?))
        }
        "library.folders" => Ok(Box::<Vec<SoundFolder>>::default()),
        "library.folderAdd" => Ok(Box::new(vec![folder()])),
        "library.folderRemove" => Ok(Box::<Vec<SoundFolder>>::default()),
        _ => Err(Refusal::new("unknown", format!("No method {name}"))),
    }
}
