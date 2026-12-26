//! The sound effects that come with the app. Projects hold copies of them.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde_json::Value;

const FOLDER: &str = "media/";
const EXTENSION: &str = ".m4a";

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Bundled {
    pub id: String,
    pub category: String,
}

static BY_FILE: LazyLock<HashMap<String, Bundled>> = LazyLock::new(|| {
    let list = include_str!("../../../../../assets/sfx/library.json");
    let list: Value = serde_json::from_str(list).expect("the app's own list of sounds is JSON");
    let sounds = list["sounds"].as_array().into_iter().flatten();
    let text = |sound: &Value, key: &str| sound[key].as_str().unwrap_or_default().to_owned();
    let entry = |sound| {
        let (id, category) = (text(sound, "id"), text(sound, "category"));
        (text(sound, "file"), Bundled { id, category })
    };
    sounds.map(entry).collect()
});

/// The bundled sound a media's path names, or numbers a copy of: "media/pop-2.m4a".
pub(crate) fn bundled_sound(path: &str) -> Option<&'static Bundled> {
    let path = path.replace('\\', "/");
    let file = path.strip_prefix(FOLDER)?;
    BY_FILE
        .get(file)
        .or_else(|| BY_FILE.get(&original_of(file)?))
}

fn original_of(file: &str) -> Option<String> {
    let copy = file.strip_suffix(EXTENSION)?;
    let numbered = copy.trim_end_matches(|digit: char| digit.is_ascii_digit());
    let name = numbered.strip_suffix('-')?;
    (numbered.len() < copy.len()).then(|| format!("{name}{EXTENSION}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbered_copies_are_the_same_sound() {
        let sound = bundled_sound("media/whoosh-deep.m4a").expect("it comes with the app");
        assert_eq!(sound.category, "whoosh");
        assert_eq!(bundled_sound("media\\whoosh-deep-12.m4a"), Some(sound));
    }

    #[test]
    fn other_files_are_not() {
        for path in [
            "whoosh-deep.m4a",
            "media/whoosh-deep-.m4a",
            "media/whoosh-deep2.m4a",
            "media/whoosh-deep-2.mp3",
            "media/whoosh-deep-2-3.m4a",
        ] {
            assert_eq!(bundled_sound(path), None, "{path}");
        }
    }
}
