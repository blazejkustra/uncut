//! What a film is meant to be, as far as its motion is concerned, from the words of the user.

use uncut_protocol::agent::Brief;

use crate::js::patterns_in_any_case;

patterns_in_any_case! {
    ONE_TAKE = r"\b(?:one|single)[- ]take\b|\boner\b|\b(?:one|single) (?:continuous|unbroken) (?:shot|take|move|camera move)\b|\bcontinuous (?:shot|take)\b|\b(?:no|zero|without(?: any)?) (?:hard )?cuts?\b";
    LOOPS = r"\bseamless(?:ly)? (?:loop|looping|loops|repeat)s?\b|\bloops? (?:seamlessly|forever|endlessly|perfectly|smoothly)\b|\b(?:looping|loopable|looped|infinite|endless) (?:video|gif|animation|clip|film|background|bg|reel)\b|\b(?:make|let|have) (?:it|the (?:film|video|animation)) loop\b|\b(?:as|into) a (?:seamless |perfect )?loop\b";
    NEGATED = r"\b(?:not|no need|needn't|isn't|aren't|don't|doesn't|do not|does not|instead of|rather than|avoid)\b[^.;!?\n]{0,30}$";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Intent {
    /// It never cuts and never rests.
    pub is_one_take: bool,
    pub is_loop: bool,
    /// Its first seconds have to stop a stranger.
    pub needs_hook: bool,
}

impl Intent {
    pub fn of(brief: Option<&Brief>, skills: &[String], request: &str, needs_hook: bool) -> Self {
        let of_brief = brief.map(|brief| {
            let notes = brief.notes.as_deref().unwrap_or_default();
            format!("{}\n{}\n{notes}", brief.film, brief.visual)
        });
        let of_brief = of_brief.unwrap_or_default();
        Self {
            is_one_take: skills.iter().any(|skill| skill == "motion-film")
                || asks(&ONE_TAKE, request)
                || asks(&ONE_TAKE, &of_brief),
            is_loop: asks(&LOOPS, request),
            needs_hook,
        }
    }
}

pub fn clauses(text: &str) -> impl Iterator<Item = &str> {
    text.split(['.', ';', '!', '?', '\n'])
}

/// Whether what a clause says up to here is turned into its opposite.
pub fn is_negated(before: &str) -> bool {
    NEGATED.is_match(before)
}

fn asks(pattern: &uncut_compat::pattern::Regex, text: &str) -> bool {
    clauses(text).any(|clause| {
        let found = pattern.find(clause);
        found.is_some_and(|found| !is_negated(&clause[..found.start()]))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loop_and_one_take_are_what_the_user_asks_for() {
        let intent = |request: &str| Intent::of(None, &[], request, false);
        assert!(intent("Make it loop, in one take").is_loop);
        assert!(intent("Make it loop, in one take").is_one_take);
        assert_eq!(
            intent("Not one take. Show the feedback loop."),
            Intent::default()
        );
    }
}
