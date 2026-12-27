//! The sound effects that are part of the program.

use std::borrow::Cow;

use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../../assets/sfx"]
#[include = "*.m4a"]
struct Effects;

pub fn file(name: &str) -> Option<Cow<'static, [u8]>> {
    Effects::get(name).map(|file| file.data)
}

#[cfg(test)]
mod tests {
    use uncut_core::library::bundled_sounds;

    use super::*;

    #[test]
    fn every_effect_of_the_list_is_in_the_program() {
        for sound in bundled_sounds() {
            assert!(file(&sound.file).is_some(), "{}", sound.file);
        }
    }
}
