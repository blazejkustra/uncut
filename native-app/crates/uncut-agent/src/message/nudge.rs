//! A turn that built a video and never asked the critic is reminded once.

use uncut_protocol::agent::Brief;

use crate::js::{patterns, patterns_in_any_case};
use crate::permissions::Access;

const MANY_GRAPHICS: usize = 3;
const MANY_EDITS: usize = 5;

patterns! {
    AT_A_MOMENT = r"(^|\s)@\d+:\d{2}";
}
patterns_in_any_case! {
    CANT_ANSWER = r"\b(?:i|we)\s*(?:can't|cannot|can not|won't|will not|am not able to|'m not able to|won't be able to)\s+(?:be\s+(?:here|around|available)\s+to\s+)?answer";
    NOBODY_ANSWERS = r"\b(?:no ?one|nobody)\s+(?:can|will|is (?:here|around|available) to)\s+answer";
    DONT_ASK = r"\b(?:don't|do not|never)\s+ask\s+(?:me\s+)?(?:any(?:thing|\s+questions?)?|questions?|for (?:approval|confirmation))";
    NO_QUESTIONS = r"\bno\s+questions(?:\s+(?:please|asked|needed))?\s*(?:[,.!;]|\n|$)";
    WITHOUT_ASKING = r"\bwithout\s+asking\b";
    DECIDE = r"\bdecide\s+(?:it\s+|everything\s+|that\s+)?(?:yourself|for yourself|on your own)\b";
    UNATTENDED = r"\bunattended\b";
}

/// Whether the prompt or the brief says that nobody will answer questions.
pub fn asks_no_questions(prompt: &str, brief: Option<&Brief>) -> bool {
    let of_brief = brief.into_iter().flat_map(|brief| {
        let texts = [Some(&brief.film), Some(&brief.visual), brief.notes.as_ref()];
        texts
            .into_iter()
            .flatten()
            .chain(&brief.hard_lines)
            .map(String::as_str)
    });
    let says = |text: &str| {
        let text = text.replace(['\u{2018}', '\u{2019}'], "'");
        [
            &CANT_ANSWER,
            &NOBODY_ANSWERS,
            &DONT_ASK,
            &NO_QUESTIONS,
            &WITHOUT_ASKING,
            &DECIDE,
            &UNATTENDED,
        ]
        .iter()
        .any(|pattern| pattern.is_match(&text))
    };
    std::iter::once(prompt).chain(of_brief).any(says)
}

/// Whether the message points at a moment of the film: a fix that the user looks at themselves.
pub fn is_a_fix(prompt: &str) -> bool {
    AT_A_MOMENT.is_match(prompt)
}

/// A turn at its end.
#[derive(Clone, Copy, Debug)]
pub struct Finished<'a> {
    pub access: Access,
    pub prompt: &'a str,
    pub brief: Option<&'a Brief>,
    pub has_storyboard: bool,
    pub was_reviewed_before: bool,
    /// It wrote the brief or proposed a storyboard.
    pub has_planned: bool,
    pub reviews: usize,
    pub graphic_writes: usize,
    pub edits: usize,
}

/// None when the turn needs no critic.
pub fn reminder(turn: &Finished<'_>) -> Option<String> {
    if is_a_fix(turn.prompt) || turn.access == Access::Look || turn.reviews > 0 {
        return None;
    }
    let (graphics, edits) = (turn.graphic_writes, turn.edits);
    let is_first_build = turn.has_planned
        && turn.has_storyboard
        && !turn.was_reviewed_before
        && graphics + edits >= 2;
    if graphics < MANY_GRAPHICS && edits < MANY_EDITS && !is_first_build {
        return None;
    }
    let counted = |count: usize, one: &str| {
        let plural = if count == 1 { "" } else { "s" };
        (count > 0).then(|| format!("{count} {one}{plural}"))
    };
    let what = [
        counted(graphics, "graphic write"),
        counted(edits, "timeline edit"),
    ];
    let what: Vec<_> = what.into_iter().flatten().collect();
    let unattended = match asks_no_questions(turn.prompt, turn.brief) {
        true => ", so a run where nobody can answer still goes through it",
        false => "",
    };
    Some(format!(
        "[Uncut] Not done yet: this turn built the video ({}) and Uncut's critic hasn't reviewed it; no review_submit ran. Run the critic loop now (docs_read production, step 6): a contact_sheet of the edit, render_frames with phone true, then mcp__uncut__review_submit, and fix its blockers. The critic never needs the user{unattended}. Only if this was a small, specific request, say that in one line and end.",
        what.join(" and ")
    ))
}
