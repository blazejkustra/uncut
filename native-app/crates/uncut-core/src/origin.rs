use uncut_model::Media;

/// How a media first came to a project of this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Capture,
    Import,
    Generated,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Capture => "capture",
            Self::Import => "import",
            Self::Generated => "generated",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        let all = [Self::Capture, Self::Import, Self::Generated];
        all.into_iter().find(|origin| origin.as_str() == name)
    }

    /// None for the sounds of the library, which every project can have again.
    pub fn of_media(media: &Media) -> Option<Self> {
        let Some(source) = &media.source else {
            return Some(Self::Import);
        };
        let first = source
            .extra
            .get("origin")
            .and_then(|origin| origin.as_str());
        Self::of(source.module.as_str(), first)
    }

    /// By the module that brought the media, and the origin that a media used again has kept.
    pub fn of(module: &str, first: Option<&str>) -> Option<Self> {
        let is_of = |family| begins_with_word(module, family);
        if ["library", "music", "sfx"].into_iter().any(is_of) {
            return None;
        }
        if module == "media.reuse"
            && let Some(origin) = first.and_then(Self::named)
        {
            return Some(origin);
        }
        let is_capture = ["capture", "argent"].into_iter().any(is_of)
            || module.ends_with(".capture")
            || module.contains(".capture.");
        Some(if is_capture {
            Self::Capture
        } else if is_of("generate") {
            Self::Generated
        } else {
            Self::Import
        })
    }
}

fn begins_with_word(text: &str, word: &str) -> bool {
    let rest = text.strip_prefix(word);
    rest.is_some_and(|rest| {
        !rest.starts_with(|next: char| next.is_ascii_alphanumeric() || next == '_')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_module_says_it() {
        for sound in ["library.sfx", "library", "music.pack", "sfx"] {
            assert_eq!(Origin::of(sound, None), None);
        }
        for capture in ["capture.screen", "argent", "uncut.capture", "a.capture.b"] {
            assert_eq!(Origin::of(capture, None), Some(Origin::Capture));
        }
        assert_eq!(Origin::of("generate.voice", None), Some(Origin::Generated));
        for import in ["", "libraryish", "generated", "captured", "import.link"] {
            assert_eq!(Origin::of(import, None), Some(Origin::Import));
        }
    }

    #[test]
    fn a_file_used_again_keeps_where_it_first_came_from() {
        let reused = |first| Origin::of("media.reuse", Some(first));
        assert_eq!(reused("capture"), Some(Origin::Capture));
        assert_eq!(reused("moon"), Some(Origin::Import));
        assert_eq!(
            Origin::of("import.file", Some("capture")),
            Some(Origin::Import)
        );
    }
}
