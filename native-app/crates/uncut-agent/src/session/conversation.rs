use super::codex::CONVERSATION as CODEX;

const LONGEST: usize = 128;

/// The id that Claude Code or Codex gave a conversation. Projects come from other people, so one that
/// a program could read as something else, like an option or a path, isn't an id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conversation(String);

impl Conversation {
    /// `saved` as the project keeps it: Codex's have a mark before them.
    pub fn parse(saved: &str) -> Option<Self> {
        let id = saved.strip_prefix(CODEX).unwrap_or(saved);
        let is_id = id.len() <= LONGEST
            && id.starts_with(|sign: char| sign.is_ascii_alphanumeric())
            && id
                .chars()
                .all(|sign| sign.is_ascii_alphanumeric() || "-_".contains(sign));
        is_id.then(|| Self(saved.to_string()))
    }

    pub fn as_saved(&self) -> &str {
        &self.0
    }

    pub fn of_claude(&self) -> Option<&str> {
        self.of_codex().is_none().then_some(&self.0)
    }

    pub fn of_codex(&self) -> Option<&str> {
        self.0.strip_prefix(CODEX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_words_without_signs_of_other_things() {
        let uuid = "7b0c6f2e-52a5-4a35-9d3a-0a1f2b3c4d5e";
        let claude = Conversation::parse(uuid).unwrap();
        assert_eq!((claude.of_claude(), claude.of_codex()), (Some(uuid), None));
        let codex = Conversation::parse(&format!("codex:{uuid}")).unwrap();
        assert_eq!((codex.of_claude(), codex.of_codex()), (None, Some(uuid)));
        let long = "a".repeat(129);
        for text in [
            "",
            "codex:",
            "-",
            "--settings",
            "-r",
            "codex:--x",
            "codex:codex:a",
            "../a",
            "a/b",
            "a b",
            "a\nb",
            "a\0",
            "a.jsonl",
            "ą",
            "https://x.test",
            &long,
        ] {
            assert_eq!(Conversation::parse(text), None, "{text:?}");
        }
    }
}
