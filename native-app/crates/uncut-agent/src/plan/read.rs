//! Plans as files or tools give them: known fields within limits, the rest left out.

use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::number::round;
use uncut_compat::text::trim;
use uncut_protocol::agent::{
    ApprovedBy, Author, Blocker, Brief, Defect, Determinism, IntendedFinding, Looked, Review,
    ReviewRange, ReviewScores, ReviewedFix, Reviewer, Storyboard, StoryboardBeat, StoryboardStatus,
    Weight,
};
use uncut_store::iso_now;

use crate::js::{head, patterns};

const VIDEO_TYPES: [&str; 11] = [
    "launch-promo",
    "product-demo",
    "tutorial",
    "talk",
    "vlog",
    "social",
    "explainer",
    "music-video",
    "meme",
    "gaming",
    "other",
];
const LONG_AGO: &str = "1970-01-01T00:00:00.000Z";

patterns! {
    IMAGE_NAME = r"^turn-[a-z0-9]+-[a-f0-9]{6}-(\d|s\d{1,2}-\d|c\d{1,4}-\d{1,7})\.(png|jpg|gif|webp)$";
}

/// Whether it names a picture in `.cache/agent-images/`.
pub fn is_image_name(name: &str) -> bool {
    IMAGE_NAME.is_match(name)
}

fn text(value: &Value, key: &str, length: usize) -> String {
    head(value[key].as_str().unwrap_or_default(), length)
}

/// None when there are no words.
fn some_text(value: &Value, key: &str, length: usize) -> Option<String> {
    Some(text(value, key, length)).filter(|text| !text.is_empty())
}

fn texts(value: &Value, key: &str, most: usize, length: usize) -> Vec<String> {
    let texts = list(value, key).iter().filter_map(Value::as_str);
    let texts = texts.filter(|text| !trim(text).is_empty());
    texts.take(most).map(|text| head(text, length)).collect()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value[key].as_array().map(Vec::as_slice).unwrap_or_default()
}

fn objects<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    list(value, key)
        .iter()
        .filter(|entry| entry.is_object() || entry.is_array())
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value[key].as_f64()
}

fn from_zero(value: &Value, key: &str) -> Option<f64> {
    number(value, key).map(|number| number.max(0.0))
}

fn some<T>(list: Vec<T>) -> Option<Vec<T>> {
    Some(list).filter(|list| !list.is_empty())
}

pub fn brief(value: &Value) -> Option<Brief> {
    value.is_object().then(|| Brief {
        film: text(value, "film", 600),
        audience: text(value, "audience", 600),
        duration: text(value, "duration", 60),
        formats: texts(value, "formats", 8, 80),
        assets: texts(value, "assets", 40, 300),
        visual: text(value, "visual", 2000),
        hard_lines: texts(value, "hardLines", 20, 300),
        deliverables: texts(value, "deliverables", 12, 200),
        notes: some_text(value, "notes", 4000),
        updated_at: some_text(value, "updatedAt", 40),
        by: match value["by"].as_str() {
            Some("agent") => Some(Author::Agent),
            Some("user") => Some(Author::User),
            _ => None,
        },
        kind: value["type"]
            .as_str()
            .filter(|kind| VIDEO_TYPES.contains(kind))
            .map(str::to_string),
        skills: some(skill_ids(texts(value, "skills", 12, 80))),
    })
}

/// Skills that come with Uncut were once named `builtin-<name>`.
fn skill_ids(ids: Vec<String>) -> Vec<String> {
    let mut known: Vec<String> = Vec::new();
    for id in ids {
        let id = id.strip_prefix("builtin-").unwrap_or(&id);
        if !known.iter().any(|known| known == id) {
            known.push(id.to_string());
        }
    }
    known
}

pub fn storyboard(value: &Value) -> Option<Storyboard> {
    value.is_object().then(|| Storyboard {
        summary: text(value, "summary", 600),
        beats: objects(value, "beats").map(beat).take(40).collect(),
        status: match value["status"].as_str() {
            Some("approved") => StoryboardStatus::Approved,
            Some("declined") => StoryboardStatus::Declined,
            _ => StoryboardStatus::Proposed,
        },
        approved_by: match value["approvedBy"].as_str() {
            Some("user") => Some(ApprovedBy::User),
            Some("setting") => Some(ApprovedBy::Setting),
            Some("agent") => Some(ApprovedBy::Agent),
            _ => None,
        },
        note: some_text(value, "note", 2000),
        updated_at: some_text(value, "updatedAt", 40),
    })
}

fn beat(value: &Value) -> StoryboardBeat {
    let start = from_zero(value, "start").unwrap_or_default();
    StoryboardBeat {
        start,
        end: number(value, "end").unwrap_or(start).max(start),
        title: text(value, "title", 120),
        entry: text(value, "entry", 600),
        exit: text(value, "exit", 600),
        purpose: text(value, "purpose", 400),
        assets: texts(value, "assets", 12, 200),
        sound: some_text(value, "sound", 200),
        still: still(value),
    }
}

fn still(value: &Value) -> Option<String> {
    value["still"]
        .as_str()
        .filter(|name| is_image_name(name))
        .map(str::to_string)
}

pub fn intended(value: &Value) -> Vec<IntendedFinding> {
    let findings = value.as_array().into_iter().flatten().filter_map(|value| {
        let from = from_zero(value, "from");
        Some(IntendedFinding {
            kind: some_text(value, "kind", 60)?,
            what: text(value, "what", 300),
            from,
            to: from.and_then(|from| Some(number(value, "to")?.max(from))),
            at: some_text(value, "at", 40).unwrap_or_else(iso_now),
        })
    });
    let mut findings: Vec<_> = findings.collect();
    findings.drain(..findings.len().saturating_sub(100));
    findings
}

pub fn review(value: &Value) -> Option<Review> {
    value.is_object().then(|| Review {
        round: round(number(value, "round").unwrap_or(1.0)).max(1.0),
        scores: scores(&value["scores"]),
        defects: objects(value, "defects").map(defect).take(12).collect(),
        notes: some_text(value, "notes", 2000),
        by: Some(match value["by"].as_str() {
            Some("critic") => Reviewer::Critic,
            _ => Reviewer::Agent,
        }),
        blockers: value["blockers"]
            .as_array()
            .map(|blockers| blockers.iter().filter_map(blocker).take(20).collect()),
        rubric: rubric(&value["rubric"]),
        video_type: some_text(value, "videoType", 40),
        sound_profile: some_text(value, "soundProfile", 20),
        intended: number(value, "intended")
            .filter(|count| *count > 0.0)
            .map(round),
        evidence: value["evidence"].as_object().map(|evidence| {
            let evidence = evidence.iter().filter_map(|(key, value)| {
                let words = value.as_str().filter(|words| !trim(words).is_empty())?;
                Some((head(key, 40), head(words, 400)))
            });
            evidence.take(12).collect()
        }),
        fixes: value["fixes"]
            .as_array()
            .map(|fixes| fixes.iter().filter_map(fix).take(10).collect()),
        error: some_text(value, "error", 400),
        determinism: value["determinism"].is_object().then(|| Determinism {
            checked: texts(&value["determinism"], "checked", 40, 120),
            differed: texts(&value["determinism"], "differed", 40, 120),
        }),
        looked: value["looked"].is_object().then(|| Looked {
            sheet: value["looked"]["sheet"] == true,
            phone: value["looked"]["phone"] == true,
        }),
        usage: None,
        passed: value["passed"] == true,
        revision: number(value, "revision"),
        at: some_text(value, "at", 40).unwrap_or_else(|| LONG_AGO.to_string()),
        turn_id: some_text(value, "turnId", 80),
        range: range(&value["range"]),
    })
}

fn scores(value: &Value) -> ReviewScores {
    let score = |key: &str| number(value, key).map(|score| score.clamp(0.0, 10.0));
    ReviewScores {
        hook: score("hook"),
        readability: score("readability"),
        motion: score("motion"),
        variety: score("variety"),
        sound: score("sound"),
        brand: score("brand"),
    }
}

fn rubric(value: &Value) -> Option<IndexMap<String, Weight>> {
    let categories = ["hook", "readability", "motion", "variety", "sound", "brand"];
    let weights = value.as_object()?.iter().filter_map(|(key, weight)| {
        let weight = match weight.as_str()? {
            "required" => Weight::Required,
            "optional" => Weight::Optional,
            "na" => Weight::Na,
            _ => return None,
        };
        categories
            .contains(&key.as_str())
            .then(|| (key.clone(), weight))
    });
    let weights: IndexMap<_, _> = weights.collect();
    (!weights.is_empty()).then_some(weights)
}

fn frame(value: &Value) -> Option<f64> {
    number(value, "frame").map(|frame| round(frame).max(0.0))
}

fn defect(value: &Value) -> Defect {
    let source = value["source"]
        .as_str()
        .filter(|source| matches!(*source, "check" | "critic"));
    Defect {
        at: from_zero(value, "at").unwrap_or_default(),
        what: text(value, "what", 300),
        fix: some_text(value, "fix", 300),
        id: some_text(value, "id", 20),
        kind: some_text(value, "kind", 40),
        source: source.map(str::to_string),
        rule: some_text(value, "rule", 60),
        to: from_zero(value, "to"),
        unresolved: (value["unresolved"] == true).then_some(true),
        frame: frame(value),
        still: still(value),
    }
}

fn blocker(value: &Value) -> Option<Blocker> {
    let source = if value["source"] == "check" {
        "check"
    } else {
        "critic"
    };
    Some(Blocker {
        id: some_text(value, "id", 20),
        kind: some_text(value, "kind", 40).unwrap_or_else(|| "other".to_string()),
        what: some_text(value, "what", 300)?,
        at: from_zero(value, "at"),
        source: source.to_string(),
        rule: some_text(value, "rule", 60),
        to: from_zero(value, "to"),
        fix: some_text(value, "fix", 300),
        unresolved: (value["unresolved"] == true).then_some(true),
        frame: frame(value),
        still: still(value),
    })
}

fn fix(value: &Value) -> Option<ReviewedFix> {
    Some(ReviewedFix {
        defect: some_text(value, "defect", 20)?,
        what: text(value, "what", 300),
        at: from_zero(value, "at"),
        verified: value["verified"] == true,
        note: some_text(value, "note", 300),
    })
}

fn range(value: &Value) -> Option<ReviewRange> {
    let whole = |key: &str| number(value, key).filter(|number| number.fract() == 0.0);
    let (from, to) = (whole("from")?, whole("to")?);
    let marker = text(value, "marker", 120);
    let marker = trim(&marker);
    (to > from).then(|| ReviewRange {
        from: from.max(0.0),
        to,
        marker: (!marker.is_empty()).then(|| marker.to_string()),
    })
}
