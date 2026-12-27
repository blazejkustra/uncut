//! Numbers, dates and signs as the words one says. Verbalis does it, which is a script.

use rquickjs::{Context, Function, Object, Runtime};

// QuickJS is built to do its maths with it.
use uncut_maths as _;

use crate::error::{Result, unusable};

const SCRIPT: &str = include_str!("../assets/verbalis/verbalis.js");
const LANGUAGES: [&str; 7] = ["en", "de", "fr", "es", "it", "pl", "pt"];

/// Each text as it is read aloud, with the language it is in.
pub(crate) fn spoken<const N: usize>(texts: [(&str, &str); N]) -> Result<[String; N]> {
    if texts
        .iter()
        .any(|(_, language)| !LANGUAGES.contains(language))
    {
        return unusable("it doesn't speak that language");
    }
    let read = || -> rquickjs::Result<Vec<String>> {
        let runtime = Runtime::new()?;
        Context::full(&runtime)?.with(|ctx| {
            ctx.eval::<(), _>(SCRIPT)?;
            let verbalis: Object = ctx.globals().get("Verbalis")?;
            let spoken: Function = verbalis.get("spoken")?;
            texts.iter().map(|text| spoken.call(*text)).collect()
        })
    };
    match read().map(<[String; N]>::try_from) {
        Ok(Ok(texts)) => Ok(texts),
        _ => unusable("the words of that text can't be read"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_become_words_in_each_language() {
        let [english, polish] =
            spoken([("It costs $25.", "en"), ("Mam 3 koty & psa.", "pl")]).unwrap();
        assert_eq!(english, "It costs twenty-five dollars.");
        assert_eq!(polish, "Mam trzy koty i psa.");
        assert!(
            LANGUAGES
                .iter()
                .all(|language| spoken([("1, 2", language)]).is_ok())
        );
    }
}
