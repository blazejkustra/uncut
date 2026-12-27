//! A sound on its way from the internet into the project.

use std::path::Path;

use reqwest::Response;
use reqwest::header::CONTENT_LENGTH;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;
use uncut_compat::number::round;
use uncut_compat::trouble;
use uncut_protocol::{AddedSound, LibraryHit, LibrarySource, Refusal};
use uncut_store::iso;
use url::Url;

use super::saving::{MediaFolder, NoFolder, NotSaved, extension_of, stem_of};
use super::sources::{Found, word_of};
use super::web::{content_type, may_be_sound};
use super::{Sounds, in_background, object, refused};

const LARGEST_SOUND: u64 = 200 * 1024 * 1024;
const TOO_LARGE: &str = "The sound's file is over 200 MB.";
const ENDINGS: [&str; 10] = [
    "mp3", "ogg", "oga", "wav", "flac", "m4a", "aac", "aif", "aiff", "opus",
];

impl Sounds {
    /// The file keeps a hidden name until it is whole and known to be a sound, and is gone if that
    /// never happens, also when nobody waits for it any more.
    pub(super) async fn download(
        &self,
        found: &Found,
        project: &Path,
    ) -> Result<AddedSound, Refusal> {
        let folder = {
            let project = project.to_path_buf();
            in_background(move || MediaFolder::of(&project).map_err(no_folder)).await?
        };
        let response = self.web.file(&found.file_url, None).await;
        let response = response.map_err(|problem| {
            refused(
                "network",
                format!("Couldn't download the sound: {problem}."),
            )
        })?;
        check(&response)?;
        let hit = &found.hit;
        let stem = stem_of(&hit.title, &hit.creator);
        let extension = extension_for(hit.filetype.as_deref(), &found.file_url);
        let part = folder.part(&stem, &extension);
        let part = part.map_err(|error| {
            let problem = format!(
                "Couldn't save the sound into the project: {}.",
                trouble::reason(&error)
            );
            refused("io", problem)
        })?;
        let hash = write(response, &part).await?;
        let tools = self.tools.clone();
        let saved = in_background(move || {
            let seconds = super::seconds_of(&tools, part.path()).ok_or_else(|| {
                let problem = "The downloaded file isn't a sound Uncut can read.";
                refused("refused", problem)
            })?;
            let saved = folder.save(&part, &stem, &extension);
            let path = saved.map_err(|problem| not_saved(problem, &stem, &extension))?;
            Ok((path, seconds))
        });
        let (path, seconds) = saved.await?;
        Ok(AddedSound {
            path,
            seconds: round(seconds * 1000.0) / 1000.0,
            name: hit.title.clone(),
            source: credit(found, &hash, (self.clock)()),
        })
    }
}

/// Refuses before anything is written.
fn check(response: &Response) -> Result<(), Refusal> {
    let status = response.status();
    if !status.is_success() {
        let did = trouble::answered(status.as_u16());
        let problem = format!("The sound couldn't be downloaded. Its server {did}.");
        return Err(refused("refused", problem));
    }
    let kind = content_type(response);
    if !may_be_sound(&kind) {
        let problem = format!("The sound's address sent {kind}, not a sound.");
        return Err(refused("refused", problem));
    }
    let length = response.headers().get(CONTENT_LENGTH);
    let length = length.and_then(|length| length.to_str().ok()?.parse::<u64>().ok());
    if length.is_some_and(|length| length > LARGEST_SOUND) {
        return Err(refused("refused", TOO_LARGE));
    }
    Ok(())
}

/// Answers with the SHA-256 of what was written.
async fn write(mut response: Response, part: &NamedTempFile) -> Result<String, Refusal> {
    let stopped = |problem: String| refused("network", format!("The download stopped: {problem}."));
    let file = part.as_file().try_clone();
    let file = file.map_err(|error| stopped(trouble::reason(&error)))?;
    let mut file = tokio::fs::File::from_std(file);
    let mut hash = Sha256::new();
    let mut length = 0;
    loop {
        let piece = response.chunk().await;
        let piece = piece.map_err(|error| stopped(uncut_media::remote::reason_of(error)))?;
        let Some(piece) = piece else {
            break;
        };
        length += piece.len() as u64;
        if length > LARGEST_SOUND {
            return Err(stopped(TOO_LARGE.to_owned()));
        }
        hash.update(&piece);
        let written = file.write_all(&piece).await;
        written.map_err(|error| stopped(trouble::reason(&error)))?;
    }
    let flushed = file.flush().await;
    flushed.map_err(|error| stopped(trouble::reason(&error)))?;
    if length == 0 {
        return Err(refused("refused", "The sound's file was empty."));
    }
    let hash = hash.finalize();
    Ok(hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn no_folder(problem: NoFolder) -> Refusal {
    let problem = match problem {
        NoFolder::Outside => {
            "The project's media folder points outside the project, so nothing was downloaded."
                .to_owned()
        }
        NoFolder::Failed(error) => format!(
            "Couldn't make the project's media folder: {}.",
            trouble::reason(&error)
        ),
    };
    refused("io", problem)
}

fn not_saved(problem: NotSaved, stem: &str, extension: &str) -> Refusal {
    let problem = match problem {
        NotSaved::NamesTaken => {
            let file = format!("{stem}.{extension}");
            format!("The project's media folder already holds 99 files named like {file}.")
        }
        NotSaved::Failed(error) => format!(
            "Couldn't save the sound into the project: {}.",
            trouble::reason(&error)
        ),
    };
    refused("io", problem)
}

/// What the source says the file is, or else how its address ends.
fn extension_for(filetype: Option<&str>, url: &str) -> String {
    let url = Url::parse(url).ok();
    let in_address = url.map(|url| extension_of(Path::new(url.path())));
    let named = [filetype.map(str::to_owned), in_address].into_iter();
    let mut known = named
        .flatten()
        .filter(|ending| ENDINGS.contains(&ending.as_str()));
    known.next().unwrap_or_else(|| "mp3".to_owned())
}

/// The `source` of the media, with all that its licence asks for.
fn credit(found: &Found, hash: &str, now: i64) -> serde_json::Map<String, serde_json::Value> {
    let LibraryHit {
        source,
        id,
        title,
        creator,
        creator_url,
        landing_url,
        provider,
        licence,
        licence_version,
        licence_url,
        attribution,
        ..
    } = &found.hit;
    let module = match source {
        LibrarySource::Openverse => uncut_core::library::OPENVERSE_MODULE,
        LibrarySource::Freesound => uncut_core::library::FREESOUND_MODULE,
    };
    let mut credit = object(serde_json::json!({
        "module": module,
        "libraryId": format!("{}:{id}", word_of(*source)),
        "title": title,
        "creator": creator,
        "creatorUrl": creator_url,
        "landingUrl": landing_url,
        "provider": provider,
        "fileUrl": found.file_url,
        "license": licence,
        "licenseVersion": licence_version,
        "licenseUrl": licence_url,
        "attribution": attribution,
        "sha256": hash,
        "downloaded": iso(now),
    }));
    credit.retain(|_, value| !value.is_null());
    credit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_named_after_what_it_is() {
        for (filetype, url, extension) in [
            (Some("ogg"), "https://x/y.mp3", "ogg"),
            (None, "https://x/y.flac", "flac"),
            (None, "https://x/Y.FLAC?a=b.exe", "flac"),
            (None, "https://x/y", "mp3"),
            (Some("exe"), "https://x/y.sh", "mp3"),
            (Some("../a"), "https://x/..", "mp3"),
        ] {
            assert_eq!(extension_for(filetype, url), extension, "{url}");
        }
    }
}
