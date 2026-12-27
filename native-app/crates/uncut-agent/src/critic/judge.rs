//! From what the critic said and what Uncut measured to the round as it is kept: which findings fail
//! it, which fixes were seen, and whether it passed.

use std::collections::HashSet;

use indexmap::IndexMap;
use uncut_compat::number::to_text;
use uncut_protocol::agent::{
    Blocker, Defect, IntendedFinding, Looked, Review, ReviewRange, ReviewScores, ReviewedFix,
    Reviewer,
};
use uncut_store::iso_now;

use super::answer::{Finding, Said};
use super::{Claim, Measured};
use crate::js::patterns_in_any_case;
use crate::plan::{CATEGORIES, Rubric};

/// The best score of a category with a finding that fails the round.
const WITH_A_BLOCKER: f64 = 5.0;
/// Seconds that a finding may move between rounds and still be the same.
const NEAR: f64 = 0.5;
const ALIKE_THERE: f64 = 0.4;
const ALIKE_ANYWHERE: f64 = 0.75;
/// How far a finding may be from the user's mark.
const SLACK: f64 = 1.0;
const MOST_DEFECTS: usize = 12;

patterns_in_any_case! {
    COUNTS_BLOCKERS = r"\b(no|zero|\d+|one|two|three|four|five|six|seven|eight|nine|ten|eleven|twelve)\s+([a-z-]+\s+)?blockers?\b";
}

pub struct Judging<'a> {
    pub rubric: &'a Rubric,
    pub claims: &'a [Claim],
    pub measured: &'a [Measured],
    pub intended: &'a [IntendedFinding],
    pub previous: Option<&'a Review>,
    pub round: usize,
    pub revision: i64,
    pub turn: &'a str,
    pub range: Option<ReviewRange>,
}

pub fn judge(said: &Said, with: &Judging) -> Review {
    let Judging { rubric, claims, .. } = with;
    let mut found = Findings {
        with,
        blockers: Vec::new(),
        defects: Vec::new(),
        dropped: 0,
    };
    for blocker in &said.blockers {
        found.add_said(blocker, true);
    }
    for measured in with.measured {
        found.add_measured(measured);
    }
    for defect in &said.defects {
        found.add_said(defect, false);
    }
    let fixes: Vec<_> = claims.iter().map(|claim| seen(claim, said)).collect();
    found.add_unseen(&fixes);
    let Findings {
        mut blockers,
        mut defects,
        dropped,
        ..
    } = found;
    defects.truncate(MOST_DEFECTS);
    for (number, blocker) in blockers.iter_mut().enumerate() {
        blocker.id = Some(format!("d{}", number + 1));
    }
    for (number, defect) in defects.iter_mut().enumerate() {
        defect.id = Some(format!("d{}", blockers.len() + number + 1));
    }
    let scores = scores_of(said, &blockers);
    let is_good = |category: &'static str| {
        let bar = rubric.bar(category).unwrap_or_default();
        score_of(&scores, category).is_some_and(|score| score >= bar)
    };
    let weights = CATEGORIES.map(|category| (category.to_string(), rubric.weight(category)));
    Review {
        round: with.round as f64,
        passed: blockers.is_empty() && rubric.scored().all(is_good),
        notes: Some(agreeing(&said.summary, blockers.len())),
        scores,
        defects,
        by: Some(Reviewer::Critic),
        blockers: Some(blockers),
        rubric: Some(IndexMap::from(weights)),
        video_type: rubric.kind.clone(),
        sound_profile: Some(rubric.sound.to_string()),
        intended: Some(dropped as f64).filter(|count| *count > 0.0),
        evidence: Some(said.evidence.clone()),
        fixes: Some(fixes).filter(|fixes| !fixes.is_empty()),
        error: None,
        determinism: None,
        looked: Some(Looked {
            sheet: true,
            phone: true,
        }),
        usage: None,
        revision: Some(with.revision as f64),
        at: iso_now(),
        turn_id: Some(with.turn.to_string()),
        range: with.range.clone(),
    }
}

struct Findings<'a> {
    with: &'a Judging<'a>,
    blockers: Vec<Blocker>,
    defects: Vec<Defect>,
    dropped: usize,
}

impl Findings<'_> {
    fn add_said(&mut self, finding: &Finding, is_blocker: bool) {
        let Finding {
            kind,
            what,
            at,
            fix,
        } = finding;
        let kinds = kind.as_deref().unwrap_or_default();
        if self.is_intended(&[kinds], *at, *at) {
            self.dropped += 1;
            return;
        }
        let unresolved = self.is_back(kinds, what, *at).then_some(true);
        let source = "critic".to_string();
        if is_blocker && self.with.rubric.hard.contains(&kinds) {
            self.blockers.push(Blocker {
                kind: kinds.to_string(),
                at: *at,
                fix: fix.clone(),
                unresolved,
                ..blocker(what, source)
            });
        } else {
            self.defects.push(Defect {
                kind: kind.clone(),
                at: at.unwrap_or_default(),
                fix: fix.clone(),
                source: Some(source),
                unresolved,
                ..defect(what)
            });
        }
    }

    fn add_measured(&mut self, measured: &Measured) {
        let Measured {
            kind,
            rule,
            what,
            at,
            to,
            is_hard,
            is_finding,
        } = measured;
        if !is_hard && !is_finding {
            return;
        }
        if self.is_intended(&[kind, rule], *at, *to) {
            self.dropped += 1;
            return;
        }
        let unresolved = self.is_back(kind, what, *at).then_some(true);
        let source = "check".to_string();
        if *is_hard {
            self.blockers.push(Blocker {
                kind: kind.clone(),
                at: *at,
                to: *to,
                rule: Some(rule.clone()),
                unresolved,
                ..blocker(what, source)
            });
        } else {
            self.defects.push(Defect {
                kind: Some(kind.clone()),
                at: at.unwrap_or_default(),
                to: *to,
                rule: Some(rule.clone()),
                source: Some(source),
                unresolved,
                ..defect(what)
            });
        }
    }

    /// A fix that the critic doesn't see fails the round. Those of one moment are one finding.
    fn add_unseen(&mut self, fixes: &[ReviewedFix]) {
        let mut unseen: Vec<(Vec<&str>, &ReviewedFix)> = Vec::new();
        for fix in fixes.iter().filter(|fix| !fix.verified) {
            let is_there = |other: &ReviewedFix| {
                let both = fix.at.zip(other.at);
                both.is_some_and(|(one, other)| (one - other).abs() < NEAR)
            };
            match unseen.iter_mut().find(|(_, other)| is_there(other)) {
                Some((ids, _)) => ids.push(&fix.defect),
                None => unseen.push((vec![&fix.defect], fix)),
            }
        }
        for (ids, fix) in unseen {
            let instead = fix.note.as_deref();
            let instead = instead.map_or(".".to_string(), |note| format!(": {note}"));
            let ids = ids.join(" and ");
            let what = format!("The fix for {ids} can't be seen on the new frames{instead}");
            let mut claims = self.with.claims.iter();
            let claim = claims.find(|claim| claim.defect == fix.defect);
            self.blockers.push(Blocker {
                kind: "unverified-fix".to_string(),
                at: fix.at,
                fix: claim.and_then(|claim| claim.fix.clone()),
                unresolved: Some(true),
                ..blocker(&what, "critic".to_string())
            });
        }
    }

    /// Whether the user said that it is meant to be so.
    fn is_intended(&self, kinds: &[&str], at: Option<f64>, to: Option<f64>) -> bool {
        self.with.intended.iter().any(|marked| {
            let is_there = match (at, marked.from) {
                (Some(at), Some(from)) => {
                    let end = to.map_or(at, |to| to.max(at));
                    end >= from - SLACK && at <= marked.to.unwrap_or(from) + SLACK
                }
                (at, from) => at.is_none() && from.is_none(),
            };
            is_there && kinds.contains(&marked.kind.as_str())
        })
    }

    /// Whether the agent said it had fixed this one.
    fn is_back(&self, kind: &str, what: &str, at: Option<f64>) -> bool {
        let Some(previous) = self.with.previous else {
            return false;
        };
        let claimed: HashSet<_> = self.with.claims.iter().map(|it| &it.defect).collect();
        let blockers = previous.blockers.iter().flatten();
        let blockers = blockers.map(|it| (&it.id, it.kind.as_str(), &it.what, it.at));
        let defects = previous.defects.iter();
        let defects = defects.map(|it| {
            let kind = it.kind.as_deref().unwrap_or_default();
            (&it.id, kind, &it.what, Some(it.at))
        });
        blockers.chain(defects).any(|(id, was_kind, was, was_at)| {
            let is_claimed = id.as_ref().is_some_and(|id| claimed.contains(id));
            let near = at.zip(was_at).is_some_and(|(a, b)| (a - b).abs() <= NEAR);
            let alike = overlap(what, was);
            is_claimed
                && was_kind == kind
                && (alike >= ALIKE_ANYWHERE || (near && alike >= ALIKE_THERE))
        })
    }
}

fn blocker(what: &str, source: String) -> Blocker {
    Blocker {
        id: None,
        kind: String::new(),
        what: what.to_string(),
        at: None,
        source,
        rule: None,
        to: None,
        fix: None,
        unresolved: None,
        frame: None,
        still: None,
    }
}

fn defect(what: &str) -> Defect {
    Defect {
        at: 0.0,
        what: what.to_string(),
        fix: None,
        id: None,
        kind: None,
        source: None,
        rule: None,
        to: None,
        unresolved: None,
        frame: None,
        still: None,
    }
}

fn seen(claim: &Claim, said: &Said) -> ReviewedFix {
    let answer = said.fixes.get(&claim.defect);
    let unsaid = || Some("the critic didn't confirm it.".to_string());
    ReviewedFix {
        defect: claim.defect.clone(),
        what: claim.what.clone(),
        at: claim.at,
        verified: answer.is_some_and(|(is_seen, _)| *is_seen),
        note: answer.map_or_else(unsaid, |(_, note)| note.clone()),
    }
}

/// The share of the words of both texts that are in each.
fn overlap(one: &str, other: &str) -> f64 {
    let words = |text: &str| -> HashSet<String> {
        let text = text.to_lowercase();
        let words = text.split(|letter: char| !letter.is_alphanumeric());
        words
            .filter(|word| !word.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (one, other) = (words(one), words(other));
    let shared = one.intersection(&other).count();
    match one.union(&other).count() {
        0 => 0.0,
        all => shared as f64 / all as f64,
    }
}

fn category_of(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "placeholder" | "missing-asset" | "font" | "brand-colour" | "invented" => "brand",
        "overflow" | "illegible" | "off-centre" | "unverified-fix" => "readability",
        "blank" => "variety",
        "sound" => "sound",
        "motion" => "motion",
        _ => return None,
    })
}

fn scores_of(said: &Said, blockers: &[Blocker]) -> ReviewScores {
    let score = |category: &str| {
        let score = *said.scores.get(category)?;
        let is_blocked = blockers
            .iter()
            .any(|it| category_of(&it.kind) == Some(category));
        Some(match is_blocked {
            true => score.min(WITH_A_BLOCKER),
            false => score,
        })
    };
    ReviewScores {
        hook: score("hook"),
        readability: score("readability"),
        motion: score("motion"),
        variety: score("variety"),
        sound: score("sound"),
        brand: score("brand"),
    }
}

pub(super) fn score_of(scores: &ReviewScores, category: &str) -> Option<f64> {
    match category {
        "hook" => scores.hook,
        "readability" => scores.readability,
        "motion" => scores.motion,
        "variety" => scores.variety,
        "sound" => scores.sound,
        "brand" => scores.brand,
        _ => None,
    }
}

/// Uncut adds findings after the critic wrote its summary, so a sentence that counts them may be
/// wrong. The count comes from the round.
fn agreeing(summary: &str, blockers: usize) -> String {
    let sentences = summary.split_inclusive(['.', '!', '?']);
    let kept = sentences.filter(|sentence| !COUNTS_BLOCKERS.is_match(sentence));
    let kept = kept.collect::<String>();
    let count = match blockers {
        0 => return kept.trim().to_string(),
        1 => "1 thing has to be fixed.".to_string(),
        count => format!("{} things have to be fixed.", to_text(count as f64)),
    };
    format!("{count} {}", kept.trim()).trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(blockers: Vec<Finding>) -> Said {
        Said {
            scores: CATEGORIES.map(|category| (category, 9.0)).into(),
            blockers,
            summary: "No blockers. It moves well.".to_string(),
            ..Said::default()
        }
    }

    fn illegible(what: &str) -> Finding {
        Finding {
            kind: Some("illegible".to_string()),
            what: what.to_string(),
            at: Some(3.0),
            fix: Some("Make it bigger.".to_string()),
        }
    }

    fn judging<'a>(rubric: &'a Rubric, claims: &'a [Claim]) -> Judging<'a> {
        Judging {
            rubric,
            claims,
            measured: &[],
            intended: &[],
            previous: None,
            round: 1,
            revision: 4,
            turn: "turn-a-000000",
            range: None,
        }
    }

    #[test]
    fn a_blocker_fails_the_round_and_caps_its_score() {
        let rubric = Rubric::of(None, &[], false, "");
        let clean = judge(&said(Vec::new()), &judging(&rubric, &[]));
        assert!(clean.passed);
        assert_eq!(clean.notes.as_deref(), Some("It moves well."));
        let failed = judge(
            &said(vec![illegible("The headline is too small")]),
            &judging(&rubric, &[]),
        );
        assert!(!failed.passed);
        assert_eq!(failed.scores.readability, Some(5.0));
        assert_eq!(
            failed.notes.as_deref(),
            Some("1 thing has to be fixed. It moves well.")
        );
    }

    #[test]
    fn a_fix_that_is_not_seen_stays_open_and_one_that_comes_back_is_the_users() {
        let rubric = Rubric::of(None, &[], false, "");
        let first = judge(
            &said(vec![illegible("The headline is too small")]),
            &judging(&rubric, &[]),
        );
        let claims = [Claim {
            defect: "d1".to_string(),
            what: "Set it larger".to_string(),
            at: Some(3.0),
            was: String::new(),
            fix: None,
        }];
        let with = Judging {
            previous: Some(&first),
            ..judging(&rubric, &claims)
        };
        let unseen = judge(&said(Vec::new()), &with);
        assert_eq!(unseen.blockers.unwrap()[0].kind, "unverified-fix");
        let mut fixed = said(vec![illegible("The headline is still too small")]);
        fixed.fixes.insert("d1".to_string(), (true, None));
        let back = judge(&fixed, &with).blockers.unwrap();
        assert_eq!((back.len(), back[0].unresolved), (1, Some(true)));
    }

    #[test]
    fn what_the_user_marked_as_intended_is_left_out() {
        let rubric = Rubric::of(None, &[], false, "");
        let intended = [IntendedFinding {
            kind: "illegible".to_string(),
            what: String::new(),
            from: Some(3.4),
            to: None,
            at: String::new(),
        }];
        let with = Judging {
            intended: &intended,
            ..judging(&rubric, &[])
        };
        let review = judge(&said(vec![illegible("Tiny")]), &with);
        assert!(review.passed && review.intended == Some(1.0));
    }
}
