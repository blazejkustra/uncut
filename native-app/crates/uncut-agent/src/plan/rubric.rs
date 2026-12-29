//! What kind of video a brief is about, and what the critic asks of that kind.

use uncut_protocol::agent::Weight::{Na, Optional, Required};
use uncut_protocol::agent::{Brief, Weight};

use super::sound::sound_profile;
use crate::js::patterns_in_any_case;

pub const CATEGORIES: [&str; 6] = ["hook", "readability", "motion", "variety", "sound", "brand"];
/// Defects of any video. One is enough to fail a round.
const DEFECTS: [&str; 9] = [
    "placeholder",
    "missing-asset",
    "font",
    "overflow",
    "illegible",
    "invented",
    "blank",
    "off-centre",
    "unverified-fix",
];

/// The kinds of video with their weights, in the order of the categories.
const KINDS: [(&str, [Weight; 6]); 11] = [
    ("launch-promo", [Required; 6]),
    (
        "product-demo",
        [Optional, Required, Optional, Optional, Optional, Required],
    ),
    (
        "tutorial",
        [Na, Required, Optional, Optional, Optional, Optional],
    ),
    ("talk", [Na, Required, Na, Optional, Optional, Optional]),
    (
        "vlog",
        [Optional, Required, Optional, Optional, Optional, Na],
    ),
    (
        "social",
        [Required, Required, Optional, Required, Optional, Optional],
    ),
    (
        "explainer",
        [Optional, Required, Required, Optional, Optional, Optional],
    ),
    (
        "music-video",
        [Optional, Optional, Required, Required, Required, Na],
    ),
    (
        "meme",
        [Required, Optional, Optional, Optional, Optional, Na],
    ),
    (
        "gaming",
        [Optional, Optional, Optional, Required, Optional, Na],
    ),
    (
        "other",
        [Optional, Required, Optional, Optional, Optional, Optional],
    ),
];

patterns_in_any_case! {
    MEME = r"\bmemes?\b|shitpost|funny edit|brainrot";
    GAMING = r"\bgaming\b|gameplay|game clip|twitch|esports|speedrun|\bfrag";
    MUSIC_VIDEO = r"music video|lyric video|visuali[sz]er|official video";
    TUTORIAL = r"tutorial|\bhow to\b|step[- ]by[- ]step|\bguide\b|lesson|course|workshop";
    TALK = r"\btalk\b|conference|keynote|meetup|lecture|panel|podcast|presentation";
    VLOG = r"\bvlog|day in the life|behind the scenes";
    LAUNCH = r"launch|announc|release|teaser|promo\b|coming soon|is here|now available";
    DEMO = r"\bdemo\b|walk ?-?through|feature tour|product tour";
    EXPLAINER = r"explain|how it works|under the hood|deep dive";
    SOCIAL = r"cut-?downs?|tiktok|\breels?\b|\bshorts\b|social";
    TALKS_TO_CAMERA = r"talking|to camera|interview|founder|speaker|podcast|webcam|selfie|vlog|presenter|keynote clip";
    SHOWS_AN_APP = r"\bdemo|walk ?-?through|tutorial|how to use|screen ?(record|cap)|recording|capture|\bui\b|app flow|onboarding|feature tour";
    EXPLAINS = r"explain|how it works|under the hood|architecture|concept|diagram|why it|deep dive";
    IS_TYPE = r"title sequence|titles|kinetic|typograph|lyric|type-?only|text-?only|manifesto|opener|intro sequence";
    IS_ONE_TAKE = r"one[- ]take|never cut|no cuts|one continuous (shot|take)|motion film|motion study|one shape|morph(s|ing)?\b|keynote[- ]style|seamless loop";
    LAUNCHES = r"launch|announc|release|teaser|promo|introduc|coming soon|is here|now available|\bship|\bv\d|version \d";
    IN_MANY_SHAPES = r"cut-?downs?|every format|all formats|multi-?format|reels.*shorts|shorts.*tiktok";
    NO_HOOK = r"\bno hook\b|hook (isn't|is not) needed|without a hook";
    NO_BRAND = r"\bno brand(ing)?\b|\bunbranded\b|without (a |the )?brand";
}

pub fn video_types() -> impl Iterator<Item = &'static str> {
    KINDS.iter().map(|(name, _)| *name)
}

pub fn is_video_type(name: &str) -> bool {
    video_types().any(|known| known == name)
}

fn words_of(brief: &Brief) -> String {
    let parts = [&brief.film, &brief.visual];
    let parts = parts.into_iter().chain(brief.notes.as_ref());
    parts.map(String::as_str).collect::<Vec<_>>().join("\n")
}

/// The kind that the words of a brief point to.
pub fn guessed_type(brief: &Brief) -> Option<&'static str> {
    let words = words_of(brief);
    let known = [
        ("meme", &MEME),
        ("gaming", &GAMING),
        ("music-video", &MUSIC_VIDEO),
        ("tutorial", &TUTORIAL),
        ("talk", &TALK),
        ("vlog", &VLOG),
        ("launch-promo", &LAUNCH),
        ("product-demo", &DEMO),
        ("explainer", &EXPLAINER),
        ("social", &SOCIAL),
    ];
    let found = known.iter().find(|(_, pattern)| pattern.is_match(&words));
    found.map(|(name, _)| *name)
}

fn skill_of(kind: &str) -> Option<&'static str> {
    match kind {
        "launch-promo" => Some("launch-promo"),
        "product-demo" | "tutorial" => Some("product-demo"),
        "talk" | "vlog" => Some("talking-head"),
        "social" | "meme" | "gaming" => Some("social-cutdown"),
        "explainer" => Some("explainer"),
        _ => None,
    }
}

/// How tall a picture is for its width: 0 wide, 1 square, 2 four by five, 3 tall.
fn shape_of(format: &str) -> Option<u8> {
    format.split_whitespace().find_map(|part| {
        let mut sides = part.split([':', 'x', '×']);
        let mut side = || sides.next()?.parse::<f64>().ok();
        let ratio = side()? / side().filter(|height| *height > 0.0)?;
        Some(match ratio {
            ..0.7 => 3,
            0.7..0.9 => 2,
            0.9..1.1 => 1,
            _ => 0,
        })
    })
}

/// Uncut's own skills that fit a brief, by name.
pub fn suggested_skills(brief: &Brief, has_kit: bool) -> Vec<String> {
    let kind = brief.kind.as_deref();
    let texts = format!("{}\n{}", words_of(brief), brief.audience);
    let with_assets = format!("{texts}\n{}", brief.assets.join("\n"));
    let talks = TALKS_TO_CAMERA.is_match(&with_assets);
    let shows_app = SHOWS_AN_APP.is_match(&with_assets);
    let explains = EXPLAINS.is_match(&texts);
    let is_type = IS_TYPE.is_match(&texts);
    let is_unclear = kind.is_none() && !talks && !shows_app && !explains && !is_type;
    let mut shapes: Vec<_> = brief.formats.iter().filter_map(|it| shape_of(it)).collect();
    shapes.sort_unstable();
    shapes.dedup();
    let delivered = format!("{texts}\n{}", brief.deliverables.join("\n"));
    let in_many_shapes = shapes.len() > 1 || IN_MANY_SHAPES.is_match(&delivered);
    let films = [
        (true, kind.and_then(skill_of)),
        (talks, Some("talking-head")),
        (
            LAUNCHES.is_match(&texts) || is_unclear,
            Some("launch-promo"),
        ),
        (shows_app, Some("product-demo")),
        (explains, Some("explainer")),
        (is_type, Some("title-sequence")),
        (in_many_shapes, Some("social-cutdown")),
    ];
    let mut skills: Vec<&str> = Vec::new();
    for skill in films.into_iter().filter(|it| it.0).filter_map(|it| it.1) {
        if skills.len() < 2 && !skills.contains(&skill) {
            skills.push(skill);
        }
    }
    if in_many_shapes && !skills.contains(&"social-cutdown") {
        skills.push("social-cutdown");
    }
    let is_one_take = IS_ONE_TAKE.is_match(&texts);
    let is_promo = skills.contains(&"launch-promo");
    let moves = kind.is_none_or(|kind| {
        ["launch-promo", "explainer", "social", "music-video"].contains(&kind)
            || is_promo
            || skills.contains(&"title-sequence")
    });
    let sounds = kind.is_none_or(|kind| kind == "product-demo" || is_promo);
    let is_branded = kind.is_none_or(|kind| weights_of(kind)[5] != Na);
    let crafts = [
        (is_one_take, "motion-film"),
        (moves && !is_one_take, "motion-craft"),
        (sounds, "sound-design"),
        (has_kit && is_branded, "brand-application"),
    ];
    skills.extend(crafts.into_iter().filter(|it| it.0).map(|it| it.1));
    skills.into_iter().map(str::to_string).collect()
}

fn weights_of(kind: &str) -> [Weight; 6] {
    let known = KINDS.iter().find(|(name, _)| *name == kind);
    known.map_or([Required; 6], |(_, weights)| *weights)
}

/// What a round of the critic is measured by.
#[derive(Clone, Debug, PartialEq)]
pub struct Rubric {
    pub kind: Option<String>,
    /// In the order of the categories.
    pub weights: [Weight; 6],
    pub sound: &'static str,
    /// The kinds of finding that fail a round.
    pub hard: Vec<&'static str>,
}

impl Rubric {
    pub fn of(brief: Option<&Brief>, skills: &[String], has_kit: bool, request: &str) -> Self {
        let sound = sound_profile(brief, skills, request);
        let kind = brief.and_then(|brief| brief.kind.clone());
        let mut hard = DEFECTS.to_vec();
        let mut weights = weights_of(kind.as_deref().unwrap_or_default());
        if kind.is_some() {
            weights = adjusted(weights, brief, skills);
        } else {
            hard.push("other");
        }
        if !has_kit {
            weights[5] = Na;
        }
        if sound == "off" {
            weights[4] = Na;
        }
        if weights[5] == Required {
            hard.push("brand-colour");
        }
        if sound == "strict" {
            hard.push("sound");
        }
        Self {
            kind,
            weights,
            sound,
            hard,
        }
    }

    pub fn weight(&self, category: &str) -> Weight {
        let place = CATEGORIES.iter().position(|known| *known == category);
        place.map_or(Na, |place| self.weights[place])
    }

    /// The least score that passes. None for what isn't scored.
    pub fn bar(&self, category: &str) -> Option<f64> {
        match self.weight(category) {
            Required => Some(8.0),
            Optional => Some(6.0),
            Na => None,
        }
    }

    pub fn scored(&self) -> impl Iterator<Item = &'static str> {
        CATEGORIES
            .into_iter()
            .filter(|category| self.bar(category).is_some())
    }
}

fn adjusted(mut weights: [Weight; 6], brief: Option<&Brief>, skills: &[String]) -> [Weight; 6] {
    let raised = [
        ("launch-promo", 0),
        ("motion-craft", 2),
        ("motion-film", 2),
        ("sound-design", 4),
        ("brand-application", 5),
    ];
    for (skill, place) in raised {
        if skills.iter().any(|used| used == skill) {
            weights[place] = Required;
        }
    }
    let words = brief.map(|brief| format!("{}\n{}", words_of(brief), brief.hard_lines.join("\n")));
    let words = words.unwrap_or_default();
    if NO_HOOK.is_match(&words) {
        weights[0] = Na;
    }
    if NO_BRAND.is_match(&words) {
        weights[5] = Na;
    }
    weights
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn brief(value: serde_json::Value) -> Brief {
        crate::plan::brief(&value).unwrap()
    }

    #[test]
    fn a_brief_says_what_kind_of_video_it_is() {
        let trip = brief(json!({ "film": "A calm day by the sea" }));
        assert_eq!(guessed_type(&trip), None);
        let launch = brief(json!({ "film": "We announce Uncut 2", "formats": ["9:16 1080x1920"] }));
        assert_eq!(guessed_type(&launch), Some("launch-promo"));
        let skills = suggested_skills(&launch, false);
        assert_eq!(skills, ["launch-promo", "motion-craft", "sound-design"]);
        let both = json!({ "film": "A talk", "type": "talk", "formats": ["16:9", "1080x1920"] });
        assert_eq!(
            suggested_skills(&brief(both), true),
            ["talking-head", "social-cutdown", "brand-application"]
        );
    }

    #[test]
    fn the_rubric_follows_the_kind_the_skills_and_the_words() {
        let tutorial = brief(json!({ "film": "How to cut", "type": "tutorial" }));
        let rubric = Rubric::of(Some(&tutorial), &["motion-craft".into()], false, "");
        let scored: Vec<_> = rubric.scored().collect();
        assert_eq!(scored, ["readability", "motion", "variety", "sound"]);
        assert_eq!(rubric.bar("motion"), Some(8.0));
        assert_eq!(rubric.bar("variety"), Some(6.0));
        assert!(!rubric.hard.contains(&"sound"));
        let silent = Rubric::of(None, &[], true, "Make it, no sound please");
        assert_eq!(silent.bar("sound"), None);
        assert_eq!(silent.bar("hook"), Some(8.0));
        assert!(silent.hard.contains(&"brand-colour"));
    }
}
