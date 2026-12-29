//! The brief, the storyboard, the reviews and what the user marked as intended: files beside
//! `project.json` that people may edit too.

mod read;
mod rubric;
mod sound;

use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;
use serde_json::Value;
use uncut_compat::json;
use uncut_protocol::agent::{
    AgentPlan, ApprovedBy, Author, Brief, IntendedFinding, PlanChange, Review, Storyboard,
    StoryboardStatus,
};
use uncut_store::{iso_now, write_in_project};

use crate::hosts::ChecksAsked;

pub use read::{brief, intended, is_image_name, review, storyboard};
pub use rubric::{CATEGORIES, Rubric, guessed_type, is_video_type, suggested_skills, video_types};
pub use sound::{request_of, sound_of, sound_profile, sound_words};

const BRIEF: &str = "brief.json";
const STORYBOARD: &str = "storyboard.json";
const INTENDED: &str = "intended.json";
const REVIEWS: &str = "reviews";

/// Files that are missing or say nothing are left out.
pub fn load(folder: &Path) -> AgentPlan {
    let file = |name: &str| json_file(&folder.join(name));
    let marked = file(INTENDED)
        .map(|value| intended(&value))
        .unwrap_or_default();
    AgentPlan {
        brief: file(BRIEF).as_ref().and_then(brief),
        storyboard: file(STORYBOARD).as_ref().and_then(storyboard),
        reviews: reviews(&folder.join(REVIEWS)),
        intended: Some(marked).filter(|marked| !marked.is_empty()),
    }
}

/// How the window checks a project that uses these skills.
pub fn checks_of(folder: &Path, skills: &[String]) -> ChecksAsked {
    checks_for(load(folder), skills, "")
}

/// Every rule, without what the user marked as intended. `request` is what the user asked for in
/// the chat, if a chat asks.
pub(crate) fn checks_for(plan: AgentPlan, skills: &[String], request: &str) -> ChecksAsked {
    ChecksAsked {
        sound: sound_profile(plan.brief.as_ref(), skills, request),
        intended: plan.intended.unwrap_or_default(),
        ..ChecksAsked::default()
    }
}

/// Oldest first.
fn reviews(folder: &Path) -> Vec<Review> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let files = entries.filter(|entry| number_of(&entry.file_name().to_string_lossy()).is_some());
    let mut reviews: Vec<_> = files
        .filter_map(|entry| review(&json_file(&entry.path())?))
        .collect();
    reviews.sort_by(|a, b| a.at.cmp(&b.at).then(a.round.total_cmp(&b.round)));
    reviews
}

/// Of "review-3.json".
fn number_of(name: &str) -> Option<u64> {
    let number = name.strip_prefix("review-")?.strip_suffix(".json")?;
    let is_number = number.bytes().all(|digit| digit.is_ascii_digit());
    is_number.then(|| number.parse().ok()).flatten()
}

/// Saves what the user changed by hand.
pub fn save(folder: &Path, change: PlanChange) -> io::Result<()> {
    if let Some(brief) = change.brief {
        let by = Some(Author::User);
        save_brief(folder, Brief { by, ..brief })?;
    }
    if let Some(mut storyboard) = change.storyboard {
        if storyboard.status == StoryboardStatus::Approved {
            storyboard.approved_by = Some(ApprovedBy::User);
        }
        save_storyboard(folder, storyboard)?;
    }
    if let Some(marked) = change.intended {
        let marked: Vec<IntendedFinding> = intended(&as_value(&marked));
        write(folder, INTENDED, &marked)?;
    }
    Ok(())
}

pub fn save_brief(folder: &Path, brief: Brief) -> io::Result<()> {
    let updated_at = Some(iso_now());
    let brief = as_value(&Brief {
        updated_at,
        ..brief
    });
    write(folder, BRIEF, &self::brief(&brief))
}

pub fn save_storyboard(folder: &Path, storyboard: Storyboard) -> io::Result<()> {
    let updated_at = Some(iso_now());
    let storyboard = as_value(&Storyboard {
        updated_at,
        ..storyboard
    });
    write(folder, STORYBOARD, &self::storyboard(&storyboard))
}

/// Keeps a round of the critic beside those before it, and says where.
pub fn save_review(folder: &Path, review: &Review) -> io::Result<String> {
    let entries = fs::read_dir(folder.join(REVIEWS))
        .into_iter()
        .flatten()
        .flatten();
    let numbers = entries.filter_map(|entry| number_of(&entry.file_name().to_string_lossy()));
    let name = format!("{REVIEWS}/review-{}.json", numbers.max().unwrap_or(0) + 1);
    write(folder, &name, &self::review(&as_value(review)))?;
    Ok(name)
}

fn write(folder: &Path, name: &str, value: &impl Serialize) -> io::Result<()> {
    let text = json::stringify_pretty(&json::canonical(as_value(value)), 2);
    write_in_project(folder, name, &(text + "\n"))
}

fn as_value(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or_default()
}

fn json_file(path: &Path) -> Option<Value> {
    json::parse(&fs::read_to_string(path).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_brief_of_the_user_is_signed_and_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let brief = brief(
            &json!({ "film": "A launch", "type": "launch-promo", "skills": ["builtin-a", "a", ""] }),
        );
        let change = PlanChange {
            brief,
            ..PlanChange::default()
        };
        save(folder.path(), change).unwrap();
        let saved = load(folder.path()).brief.unwrap();
        assert_eq!(
            (saved.film.as_str(), saved.by),
            ("A launch", Some(Author::User))
        );
        assert_eq!(saved.skills, Some(vec!["a".to_string()]));
        assert!(saved.updated_at.is_some());
    }

    #[test]
    fn the_window_checks_with_the_skills_of_the_project() {
        let folder = tempfile::tempdir().unwrap();
        let meme = json!({ "film": "Trains", "type": "meme" });
        fs::write(folder.path().join(BRIEF), meme.to_string()).unwrap();
        assert_eq!(checks_of(folder.path(), &[]).sound, "loose");
        let skills = ["sound-design".to_owned()];
        assert_eq!(checks_of(folder.path(), &skills).sound, "strict");
    }

    #[test]
    fn a_file_with_nonsense_in_it_is_read_as_far_as_it_goes() {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join(BRIEF), "{").unwrap();
        fs::write(
            folder.path().join(STORYBOARD),
            r#"{"beats":[7,{"start":-2,"end":1}]}"#,
        )
        .unwrap();
        let plan = load(folder.path());
        assert!(plan.brief.is_none());
        let beats = plan.storyboard.unwrap().beats;
        assert_eq!((beats.len(), beats[0].start, beats[0].end), (1, 0.0, 1.0));
    }
}
