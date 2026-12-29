//! Uncut's critic: a Claude of its own that sees only frames, the user's words and the plan, and
//! judges a film that another agent built.

mod answer;
mod ask;
mod cast;
mod intent;
mod judge;
mod moments;
mod motion;
mod outlook;
mod picture;
mod run;
mod typed;

pub use answer::{Said, read};
pub use ask::{Asked, message};
pub use cast::{Cast, footage_share, without_footage};
pub use intent::Intent;
pub use judge::{Judging, judge, score_of};
pub use moments::{anchors, closer_frames, drop_of, promised_words, runs, scan_frames, strips};
pub use motion::{Facts, Film, scan};
pub use outlook::{Outlook, ROUNDS, TURN_ROUNDS, next_steps, outlook};
pub use picture::flat_share;
pub use run::{Program, run};
pub use typed::about_typing;

/// What the agent says it fixed.
#[derive(Clone, Debug, PartialEq)]
pub struct Claim {
    /// The id of the finding in the last round.
    pub defect: String,
    pub what: String,
    pub at: Option<f64>,
    /// The finding as the critic told it.
    pub was: String,
    pub fix: Option<String>,
}

/// Something that Uncut measured itself. Times are in seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measured {
    pub kind: String,
    /// The rule with its family, "sound:density" for example.
    pub rule: String,
    pub what: String,
    pub at: Option<f64>,
    pub to: Option<f64>,
    /// Fails the round when the video treats its kind as a defect that does.
    pub is_hard: bool,
    /// Told as a finding too, and not only to the critic.
    pub is_finding: bool,
}

#[derive(Clone, Debug)]
pub struct Shown {
    pub label: String,
    pub picture: crate::hosts::Picture,
}
