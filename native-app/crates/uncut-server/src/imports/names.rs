use std::collections::HashSet;
use std::sync::Arc;
use std::sync::LazyLock;

use regex::Regex;
use uncut_model::{Project, Track};

const LONGEST_STEM: usize = 40;

static CAMERA: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let prefix = "(DJI|IMG|MVI|DSC|DSCF|MAH|VID|PXL|GOPR)[_-]?";
    let number = "(?:([0-9]{8})[_-]([0-9]{6,9})|(?:[0-9]{8,14}[_-])?([0-9]{3,}))";
    ignoring_case(&format!("^{prefix}{number}(?:[_-][A-Z0-9]{{1,4}})?$"))
});
static GOPRO: LazyLock<Option<Regex>> =
    LazyLock::new(|| ignoring_case("^(G[XHL])[0-9]{2}([0-9]{4})$"));
static SONY: LazyLock<Option<Regex>> =
    LazyLock::new(|| ignoring_case("^(C[0-9]{4})(?:M[0-9]{2})?$"));
static SHORT_EXTENSION: LazyLock<Option<Regex>> =
    LazyLock::new(|| ignoring_case(r"\.[A-Z0-9]{2,4}$"));

fn ignoring_case(pattern: &str) -> Option<Regex> {
    Regex::new(&format!("(?i-u:{pattern})")).ok()
}

/// A short name for a file that a camera named: `DJI_20261013182112_0042_D.MP4` is "DJI 0042".
pub(super) fn camera_name(file_name: &str) -> Option<String> {
    let extension = SHORT_EXTENSION.as_ref()?.find(file_name);
    let stem = &file_name[..extension.map_or(file_name.len(), |found| found.start())];
    if let Some(camera) = CAMERA.as_ref()?.captures(stem) {
        let digits = camera.get(3).or(camera.get(4))?.as_str();
        let last = if digits.len() > 6 {
            &digits[digits.len() - 4..]
        } else {
            digits
        };
        return Some(format!("{} {last}", camera[1].to_ascii_uppercase()));
    }
    if let Some(camera) = GOPRO.as_ref()?.captures(stem) {
        return Some(format!("{} {}", camera[1].to_ascii_uppercase(), &camera[2]));
    }
    let camera = SONY.as_ref()?.captures(stem)?;
    Some(camera[1].to_ascii_uppercase())
}

/// "DJI_0005 (final).MP4" is `m-dji-0005-final`, with a number when that is taken. Takes the id.
pub(super) fn media_id(name: &str, taken: &mut HashSet<String>) -> String {
    let id = format!("m-{}", stem_of_id(name));
    let numbered = (2..).map(|number| format!("{id}-{number}"));
    let mut candidates = std::iter::once(id.clone()).chain(numbered);
    let free = candidates.find(|id| !taken.contains(id));
    let id = free.unwrap_or(id);
    taken.insert(id.clone());
    id
}

fn stem_of_id(name: &str) -> String {
    let dot = name.rfind('.').filter(|dot| dot + 1 < name.len());
    let stem = name[..dot.unwrap_or(name.len())].to_lowercase();
    let is_plain = |character: char| character.is_ascii_lowercase() || character.is_ascii_digit();
    let words = stem.split(|character| !is_plain(character));
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let mut stem = words.join("-");
    stem.truncate(LONGEST_STEM);
    if stem.is_empty() {
        "media".to_string()
    } else {
        stem
    }
}

/// Every id that has to be the only one of its kind.
pub(super) fn all_ids(project: &Project) -> HashSet<String> {
    let mut ids: HashSet<_> = project.media.iter().map(|media| media.id.clone()).collect();
    ids.extend(ids_of_tracks(&project.tracks));
    for scene in project.scenes.iter().flatten() {
        ids.insert(scene.id.clone());
    }
    for sequence in project.sequences.iter().flatten() {
        ids.insert(sequence.id.clone());
        ids.extend(ids_of_tracks(&sequence.tracks));
    }
    ids
}

fn ids_of_tracks(tracks: &[Arc<Track>]) -> impl Iterator<Item = String> {
    tracks.iter().flat_map(|track| {
        let items = track.items.iter().map(|item| item.id.clone());
        std::iter::once(track.id.clone()).chain(items)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_named_by_cameras_get_short_names() {
        let named = [
            ("DJI_20261013182112_0042_D.MP4", "DJI 0042"),
            ("IMG_1234.HEIC", "IMG 1234"),
            ("VID_20240101_123456.mp4", "VID 123456"),
            ("PXL_20240101_123456789.mp4", "PXL 6789"),
            ("gx010042.mp4", "GX 0042"),
            ("C0001M01.MXF", "C0001"),
        ];
        for (file, name) in named {
            assert_eq!(camera_name(file).as_deref(), Some(name), "{file}");
        }
        for file in ["holiday.mp4", "IMG_12.png", "DJI.mp4", "ＩＭＧ_1234.png"] {
            assert_eq!(camera_name(file), None, "{file}");
        }
    }

    #[test]
    fn ids_come_from_names_and_are_unique() {
        let mut taken = HashSet::new();
        let ids = ["DJI_0005 (final).MP4", "dji 0005 final", "żółć.mov", ".mp4"]
            .map(|name| media_id(name, &mut taken));
        assert_eq!(
            ids,
            [
                "m-dji-0005-final",
                "m-dji-0005-final-2",
                "m-media",
                "m-media-2"
            ]
        );
        let long = media_id(&"a".repeat(90), &mut taken);
        assert_eq!(long.len(), 42);
    }
}
