//! Whether another round may follow, and what the agent does next.

use uncut_compat::number::{round, to_text};
use uncut_protocol::agent::{Blocker, Review};

use super::judge::score_of;
use crate::plan::Rubric;

/// Rounds of a turn for one part of the timeline.
pub const ROUNDS: usize = 3;
/// Rounds of a turn for all its parts.
pub const TURN_ROUNDS: usize = 15;

#[derive(Clone, Debug, PartialEq)]
pub enum Outlook {
    Passed,
    /// So many more rounds may follow.
    GoOn(usize),
    /// The last round there is.
    Capped,
    /// Everything left came back after a fix.
    Unresolved,
    /// The round found what the one before it found.
    SameAgain,
    /// Nothing fails it, and the scores don't get better.
    NoBetter,
}

/// `before` is the round before, also one of an earlier turn.
pub fn outlook(review: &Review, before: Option<&Review>, rubric: &Rubric, left: usize) -> Outlook {
    let blockers = review.blockers.as_deref().unwrap_or_default();
    if review.passed {
        return Outlook::Passed;
    }
    if left == 0 {
        return Outlook::Capped;
    }
    if !blockers.is_empty() && blockers.iter().all(|it| it.unresolved == Some(true)) {
        return Outlook::Unresolved;
    }
    let Some(before) = before.filter(|before| !before.passed) else {
        return Outlook::GoOn(left);
    };
    if moments(blockers) != moments(before.blockers.as_deref().unwrap_or_default()) {
        return Outlook::GoOn(left);
    }
    if !blockers.is_empty() {
        return Outlook::SameAgain;
    }
    match shortfall(review, rubric) >= shortfall(before, rubric) {
        true => Outlook::NoBetter,
        false => Outlook::GoOn(left),
    }
}

/// The ids change from round to round, the moments don't.
fn moments(blockers: &[Blocker]) -> Vec<String> {
    let moment = |it: &Blocker| match it.at {
        Some(at) => to_text(round(at * 2.0) / 2.0),
        None => format!("{}:{}", it.kind, it.what),
    };
    let mut moments: Vec<_> = blockers.iter().map(moment).collect();
    moments.sort();
    moments
}

fn low<'a>(review: &'a Review, rubric: &'a Rubric) -> impl Iterator<Item = (&'static str, f64)> {
    rubric.scored().filter_map(|category| {
        let bar = rubric.bar(category)?;
        let score = score_of(&review.scores, category)?;
        (score < bar).then_some((category, bar - score))
    })
}

fn shortfall(review: &Review, rubric: &Rubric) -> f64 {
    low(review, rubric).map(|(_, points)| points).sum()
}

impl Outlook {
    pub fn may_go_on(&self) -> bool {
        matches!(self, Self::GoOn(_))
    }

    /// For the user, under the round.
    pub fn line(&self, review: &Review) -> &'static str {
        match self {
            Self::Passed if !review.defects.is_empty() => {
                "What is left is small and doesn't have to be fixed."
            }
            Self::Passed => "Nothing left to fix.",
            Self::GoOn(_) => "The agent fixes them and asks again.",
            Self::Capped => "This was the last round. What is left is up to you.",
            Self::Unresolved => "These came back after a fix. What is left is up to you.",
            Self::SameAgain => "The same things came back, so the critic stopped.",
            Self::NoBetter => "The scores don't get better any more, so the critic stopped.",
        }
    }

    fn why(&self) -> &'static str {
        match self {
            Self::Passed | Self::GoOn(_) => "",
            Self::Capped => "the most rounds of a turn",
            Self::Unresolved => "every blocker left came back after a fix",
            Self::SameAgain => "the same blockers came back",
            Self::NoBetter => "no blockers, but the scores under the bar didn't improve",
        }
    }
}

/// For the agent.
pub fn next_steps(review: &Review, outlook: &Outlook, rubric: &Rubric, fps: f64) -> String {
    if review.passed {
        return "Uncut's critic passed it. Run project_check, fix its warnings, then tell the user in a line or two.".to_string();
    }
    let blockers = review.blockers.as_deref().unwrap_or_default();
    let named = |it: &&Blocker| {
        let id = it.id.as_deref().unwrap_or("?");
        let at = it.at.map(|at| {
            let frame = to_text(round(at * fps));
            format!(" at {} s (f {frame})", to_text(at))
        });
        format!("{id} {}{}", it.kind, at.unwrap_or_default())
    };
    let is_back = |it: &&Blocker| it.unresolved == Some(true);
    let open: Vec<_> = blockers.iter().filter(|it| !is_back(it)).collect();
    let back: Vec<_> = blockers.iter().filter(is_back).collect();
    let mut told = Vec::new();
    if !open.is_empty() {
        let list: Vec<_> = open.iter().map(named).collect();
        told.push(format!(
            "Blockers (any one fails the round): {}.",
            list.join("; ")
        ));
    }
    if !back.is_empty() {
        let list: Vec<_> = back.iter().map(named).collect();
        told.push(format!("Unresolved (back after your fix, so don't try them again): {}. Ask the user about these with ask_user: keep them as they are, or how they want them.", list.join("; ")));
    }
    let low: Vec<_> = low(review, rubric).map(|(category, _)| category).collect();
    if !low.is_empty() {
        told.push(format!("Under the bar: {}.", low.join(", ")));
    }
    let told = told.join(" ");
    match outlook {
        Outlook::GoOn(left) => {
            let rounds = if *left == 1 {
                "1 more round is"
            } else {
                "more rounds are"
            };
            format!(
                "Not passed; {rounds} open. {told} Fix every blocker first, at its moment and as its fix says, then the scores under the bar and the worst defects. After the edit, render_frames the frames of each fixed moment and look: a fix you haven't seen can't be claimed. Then review_submit with fixes [{{\"defect\":\"d1\",\"what\":\"what you changed\"}}]."
            )
        }
        _ => format!(
            "That was the last round ({}): stop fixing. In your final reply tell the user plainly that the critic didn't pass it and what is still wrong, every open blocker with its time and the worst defects. {told} Don't say it passed.",
            outlook.why()
        ),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn round(value: serde_json::Value) -> Review {
        let mut whole = json!({ "round": 1, "scores": { "hook": 9, "readability": 9, "motion": 9, "variety": 9, "sound": 9 }, "defects": [], "passed": false, "at": "" });
        let given = value.as_object().unwrap().clone();
        whole.as_object_mut().unwrap().extend(given);
        serde_json::from_value(whole).unwrap()
    }

    fn blank(at: f64) -> serde_json::Value {
        json!({ "kind": "blank", "what": "Black", "at": at, "source": "critic" })
    }

    #[test]
    fn it_stops_when_fixing_brings_nothing() {
        let rubric = Rubric::of(None, &[], false, "");
        let see = |now: &Review, before: Option<&Review>, left| outlook(now, before, &rubric, left);
        let one = round(json!({ "blockers": [blank(2.0)] }));
        let moved = round(json!({ "blockers": [blank(5.0)] }));
        assert_eq!(see(&one, None, 2), Outlook::GoOn(2));
        assert_eq!(see(&one, None, 0), Outlook::Capped);
        assert_eq!(see(&moved, Some(&one), 1), Outlook::GoOn(1));
        assert_eq!(see(&one, Some(&one), 1), Outlook::SameAgain);
        let mut stuck = blank(2.0);
        stuck["unresolved"] = true.into();
        let stuck = round(json!({ "blockers": [stuck] }));
        assert_eq!(see(&stuck, Some(&moved), 1), Outlook::Unresolved);
        let dull = round(json!({ "blockers": [], "scores": { "hook": 6 } }));
        let duller = round(json!({ "blockers": [], "scores": { "hook": 5 } }));
        assert_eq!(see(&dull, Some(&dull), 1), Outlook::NoBetter);
        assert_eq!(see(&dull, Some(&duller), 1), Outlook::GoOn(1));
        assert_eq!(
            see(&round(json!({ "passed": true })), None, 0),
            Outlook::Passed
        );
    }
}
