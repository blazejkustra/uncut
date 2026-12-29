use uncut_compat::text::trim;

/// A language a subtitle track can be in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubtitleLanguage {
    /// ISO 639-1.
    pub code: &'static str,
    /// ISO 639-2, as files have it.
    pub tag: &'static str,
    pub name: &'static str,
}

const fn language(code: &'static str, tag: &'static str, name: &'static str) -> SubtitleLanguage {
    SubtitleLanguage { code, tag, name }
}

/// The languages the export offers.
pub const LANGUAGES: [SubtitleLanguage; 21] = [
    language("en", "eng", "English"),
    language("pl", "pol", "Polish"),
    language("de", "ger", "German"),
    language("fr", "fre", "French"),
    language("es", "spa", "Spanish"),
    language("it", "ita", "Italian"),
    language("pt", "por", "Portuguese"),
    language("nl", "dut", "Dutch"),
    language("sv", "swe", "Swedish"),
    language("no", "nor", "Norwegian"),
    language("da", "dan", "Danish"),
    language("fi", "fin", "Finnish"),
    language("cs", "cze", "Czech"),
    language("uk", "ukr", "Ukrainian"),
    language("ru", "rus", "Russian"),
    language("tr", "tur", "Turkish"),
    language("ja", "jpn", "Japanese"),
    language("ko", "kor", "Korean"),
    language("zh", "chi", "Chinese"),
    language("hi", "hin", "Hindi"),
    language("ar", "ara", "Arabic"),
];

/// `en`, `eng` or `en-US` as a file's three letters. `und` for what isn't a language.
pub fn language_tag(code: Option<&str>) -> String {
    let code = trim(code.unwrap_or_default()).to_lowercase();
    let code = code.split(['-', '_']).next().unwrap_or_default();
    let mut known = LANGUAGES.iter();
    let known = known.find(|language| language.code == code || language.tag == code);
    let is_tag = code.len() == 3 && code.bytes().all(|letter| letter.is_ascii_lowercase());
    match known {
        Some(language) => language.tag.to_owned(),
        None if is_tag => code.to_owned(),
        None => "und".to_owned(),
    }
}

/// A language by its code, its tag or its English name.
pub fn language_named(name: &str) -> Option<&'static SubtitleLanguage> {
    let name = trim(name).to_lowercase();
    let is_named = |language: &&SubtitleLanguage| {
        language.code == name || language.tag == name || language.name.to_lowercase() == name
    };
    LANGUAGES.iter().find(is_named)
}
