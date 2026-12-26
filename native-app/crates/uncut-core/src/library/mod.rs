//! The sound library: what comes with the app, how a search finds a sound, and the credits of the
//! sounds in a project.

mod aliases;
mod credits;
mod files;
mod pack;
mod search;

use uncut_compat::number::{round, to_fixed};

pub use aliases::{SOUND_ALIASES, SoundAlias};
pub use credits::{Credit, Credits, Licence, attribution_line, licence_url};
pub use files::{SoundFile, find_files};
pub use pack::{
    BundledSound, EFFECT_CATEGORIES, MUSIC_GENRES, QuickSearch, bundled_sounds, find_bundled,
};
pub use search::{Candidate, Query, SoundKind, alias_of};

/// The modules in the `source` of a media from the library.
pub const OPENVERSE_MODULE: &str = "library.openverse";
pub const FREESOUND_MODULE: &str = "library.freesound";
pub const BUNDLED_MODULE: &str = "library.bundled";
pub const FOLDER_MODULE: &str = "library.folder";

/// "0.7 s", and from ten seconds on "1:56".
pub fn length_label(seconds: f64) -> String {
    if seconds < 10.0 {
        return format!("{} s", to_fixed(seconds, 1));
    }
    let minutes = (seconds / 60.0).floor();
    format!("{minutes}:{:02}", round(seconds % 60.0))
}

/// Why a source can't be searched now, and when it can again.
pub fn limit_sentence(source: &str, is_daily: bool, milliseconds_left: f64) -> String {
    let seconds = (milliseconds_left / 1000.0).ceil().max(1.0);
    let when = if seconds < 90.0 {
        format!("in {seconds} s")
    } else if seconds < 5400.0 {
        format!("in {} min", (seconds / 60.0).ceil())
    } else {
        "tomorrow".to_owned()
    };
    let which = if is_daily { "daily " } else { "" };
    format!("{source}'s {which}search limit is reached. Try again {when}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_and_limits_in_words() {
        assert_eq!(length_label(0.72), "0.7 s");
        assert_eq!(length_label(115.8), "1:56");
        assert_eq!(
            limit_sentence("Openverse", false, 42_000.0),
            "Openverse's search limit is reached. Try again in 42 s."
        );
        assert_eq!(
            limit_sentence("Openverse", true, 50_400_000.0),
            "Openverse's daily search limit is reached. Try again tomorrow."
        );
        assert_eq!(
            limit_sentence("Freesound", false, 300_000.0),
            "Freesound's search limit is reached. Try again in 5 min."
        );
    }
}
