//! The `<plan>` block: the brief, the storyboard and the last review.

use uncut_compat::number::to_text;
use uncut_protocol::agent::{
    AgentPlan, ApprovedBy, Author, Brief, Review, ReviewScores, Reviewer, Storyboard,
};

use super::brand::{line, listed};

/// Empty when nothing is planned: a small edit needs no plan.
pub fn block(plan: &AgentPlan) -> String {
    let parts = [
        plan.brief.as_ref().map(brief),
        plan.storyboard.as_ref().map(storyboard),
        plan.reviews.last().map(review),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    if parts.is_empty() {
        return String::new();
    }
    format!("<plan>\n{}\n</plan>", parts.join("\n"))
}

/// For an agent at work: what the user changed meanwhile.
pub fn changed_by_user(plan: &AgentPlan, brief: bool, storyboard: bool) -> Option<String> {
    let brief = plan.brief.as_ref().filter(|_| brief).map(self::brief);
    let storyboard = plan.storyboard.as_ref().filter(|_| storyboard);
    let storyboard = storyboard.map(self::storyboard);
    let what = match (&brief, &storyboard) {
        (Some(_), Some(_)) => "brief and the storyboard",
        (Some(_), None) => "brief",
        (None, Some(_)) => "storyboard",
        (None, None) => return None,
    };
    let now: Vec<_> = brief.into_iter().chain(storyboard).collect();
    Some(format!(
        "The user changed the {what} while you work. Follow it from now on, over what you planned:\n<plan>\n{}\n</plan>",
        now.join("\n")
    ))
}

fn brief(brief: &Brief) -> String {
    let by = if brief.by == Some(Author::User) {
        " (edited by the user)"
    } else {
        ""
    };
    let lines = [
        Some(format!("Brief{by}:")),
        line(" film", &brief.film),
        line(" type", brief.kind.as_deref().unwrap_or_default()),
        line(" audience", &brief.audience),
        line(" duration", &brief.duration),
        listed(" formats", brief.formats.clone()),
        listed(" assets", brief.assets.clone()),
        line(" visual", &brief.visual),
        listed(" hard lines", brief.hard_lines.clone()),
        listed(" deliverables", brief.deliverables.clone()),
        line(" notes", brief.notes.as_deref().unwrap_or_default()),
    ];
    lines.into_iter().flatten().collect::<Vec<_>>().join("\n")
}

fn storyboard(storyboard: &Storyboard) -> String {
    let note = storyboard.note.as_ref().filter(|note| !note.is_empty());
    let note = note
        .map(|note| format!("; the user said: {note}"))
        .unwrap_or_default();
    let whose = match storyboard.approved_by {
        Some(ApprovedBy::User) => "your plan, changed by the user",
        _ => "your plan",
    };
    let beats = storyboard.beats.iter().enumerate().map(|(index, beat)| {
        let assets = match beat.assets.is_empty() {
            true => String::new(),
            false => format!(" [{}]", beat.assets.join(", ")),
        };
        let sound = beat.sound.as_ref().filter(|sound| !sound.is_empty());
        let sound = sound
            .map(|sound| format!(" on {sound}"))
            .unwrap_or_default();
        format!(
            "{}. {}–{} s {}: {} → {} ({}){assets}{sound}",
            index + 1,
            to_text(beat.start),
            to_text(beat.end),
            beat.title,
            beat.entry,
            beat.exit,
            beat.purpose
        )
    });
    let beats = beats.collect::<Vec<_>>().join("\n");
    format!(
        "Storyboard ({whose}{note}): {}\n{beats}",
        storyboard.summary
    )
}

fn scores(scores: &ReviewScores) -> String {
    let named = [
        ("hook", scores.hook),
        ("readability", scores.readability),
        ("motion", scores.motion),
        ("variety", scores.variety),
        ("sound", scores.sound),
        ("brand", scores.brand),
    ];
    let given = named
        .iter()
        .filter_map(|(name, score)| Some(format!("{name} {}", to_text((*score)?))));
    given.collect::<Vec<_>>().join(", ")
}

/// With what it found by id, so that the next round can name what was fixed.
fn review(review: &Review) -> String {
    let by = match review.by {
        Some(Reviewer::Critic) => "Uncut's critic",
        _ => "your own, before the critic",
    };
    let part = review.range.as_ref().map(|range| match &range.marker {
        Some(marker) if !marker.is_empty() => format!(" of \"{marker}\""),
        _ => format!(
            " of frames {} to {}",
            to_text(range.from),
            to_text(range.to)
        ),
    });
    let id = |id: &Option<String>| id.clone().unwrap_or_else(|| "?".to_string());
    let blockers = review.blockers.iter().flatten().map(|blocker| {
        let at = blocker
            .at
            .map(|at| format!(" at {} s", to_text(at)))
            .unwrap_or_default();
        format!(
            "{} blocker {}{at}: {}",
            id(&blocker.id),
            blocker.kind,
            blocker.what
        )
    });
    let defects = review.defects.iter();
    let defects = defects.map(|defect| {
        format!(
            "{} at {} s: {}",
            id(&defect.id),
            to_text(defect.at),
            defect.what
        )
    });
    let open: Vec<_> = blockers.chain(defects).collect();
    let open = match open.is_empty() || review.passed {
        true => String::new(),
        false => format!("\n{}", open.join("\n")),
    };
    let outcome = if review.passed {
        " (passed)"
    } else {
        " (not passed)"
    };
    let error = review.error.as_ref().filter(|error| !error.is_empty());
    let error = error.map(|error| format!(", {error}")).unwrap_or_default();
    format!(
        "Last review ({by}): round {}{}, {}{outcome}{error}.{open}",
        to_text(review.round),
        part.unwrap_or_default(),
        scores(&review.scores)
    )
}
