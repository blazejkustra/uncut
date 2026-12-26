//! A check without its evidence says so.

use std::collections::HashSet;

use serde_json::{Value, json};
use uncut_checks::{
    BrandPalette, Evidence, GraphicFonts, Missing, NoEvidence, Report, Request, RuleSet, run,
};
use uncut_model::{Id, JsonField, Project};

struct Known {
    speech: HashSet<Id>,
    brand: BrandPalette,
}

impl Evidence for Known {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        Some(&self.speech)
    }

    fn brand(&self) -> Option<Option<&BrandPalette>> {
        Some(Some(&self.brand))
    }

    fn has_font(&self, _family: &str) -> Option<bool> {
        Some(false)
    }

    fn graphic_fonts(&self, _src: &str) -> Option<GraphicFonts> {
        let asked = vec!["Papyrus".to_owned(), "Uncut Own".to_owned()];
        let own = vec!["uncut own".to_owned()];
        Some(GraphicFonts { asked, own })
    }
}

fn film() -> Project {
    let clip = json!({ "id": "talk", "type": "clip", "media": "cam", "duration": 300 });
    let title = json!({
        "id": "title", "type": "text", "text": "Hello there", "start": 0, "duration": 300,
        "style": { "font": "Papyrus", "color": "#ff0000" },
    });
    let logo = json!({
        "id": "logo", "type": "graphic", "src": "graphics/logo.html", "start": 0, "duration": 300,
    });
    let song = json!({
        "id": "song", "type": "audio", "media": "music", "start": 0, "duration": 300,
        "fadeIn": 10, "fadeOut": 10,
    });
    let project = json!({
        "format": "uncut/0",
        "name": "Film",
        "canvas": { "width": 1080, "height": 1350, "fps": 30 },
        "media": [
            { "id": "cam", "kind": "video", "name": "cam.mp4", "path": "media/cam.mp4", "probe": { "hasAudio": true } },
            { "id": "music", "kind": "audio", "name": "music", "path": "media/music.mp3" },
        ],
        "tracks": [
            { "id": "titles", "kind": "text", "name": "Titles", "items": [title] },
            { "id": "over", "kind": "video", "name": "Video 2", "items": [logo] },
            { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [clip] },
            { "id": "music-track", "kind": "audio", "name": "Music", "items": [song] },
        ],
    });
    Project::from_value(project).expect("a project")
}

fn agent_report(evidence: &dyn Evidence) -> Report {
    let request = Request {
        rules: RuleSet::Agent,
        ..Request::default()
    };
    run(&film(), evidence, request)
}

fn rules_in(report: &Report) -> Vec<&str> {
    report
        .checks
        .iter()
        .map(|check| check.rule.as_str())
        .collect()
}

#[test]
fn nothing_known_is_no_pass() {
    let report = agent_report(&NoEvidence);
    let gaps: Vec<_> = report
        .gaps
        .iter()
        .map(|gap| (gap.rule.as_str(), gap.missing.clone()))
        .collect();
    let expected = [
        ("music-ducking", Missing::SpeechMedia),
        ("brand-colours", Missing::BrandKit),
        ("font-missing", Missing::Font("Papyrus".to_owned())),
        (
            "font-missing",
            Missing::GraphicFonts("graphics/logo.html".to_owned()),
        ),
    ];
    assert_eq!(gaps, expected);
    let found = rules_in(&report);
    for (rule, _) in expected {
        assert!(!found.contains(&rule), "{rule} found something unseen");
    }
}

#[test]
fn everything_known_leaves_no_gap() {
    let known = Known {
        speech: HashSet::from(["cam".to_owned()]),
        brand: BrandPalette {
            kit: "Acme".to_owned(),
            colours: vec!["#fff".to_owned(), "#e00000".to_owned()],
        },
    };
    let report = agent_report(&known);
    assert_eq!(report.gaps, []);
    let found = rules_in(&report);
    for rule in ["music-ducking", "brand-colours"] {
        assert!(found.contains(&rule), "{rule} is silent: {found:?}");
    }
    let fonts = report
        .checks
        .iter()
        .filter(|check| check.rule == "font-missing");
    let messages: Vec<_> = fonts.map(|check| check.finding.message.as_str()).collect();
    assert_eq!(messages.len(), 2);
    assert!(messages[1].contains("asks for \"Papyrus\", which isn't"));
}

#[test]
fn the_editor_asks_only_about_speech() {
    let report = run(&film(), &NoEvidence, Request::default());
    let missing: Vec<_> = report.gaps.iter().map(|gap| &gap.missing).collect();
    assert_eq!(missing, [&Missing::SpeechMedia]);
}

#[test]
fn a_rule_that_is_off_has_no_gap() {
    let without = ["music-ducking".to_owned()];
    let request = Request {
        without: &without,
        ..Request::default()
    };
    assert_eq!(run(&film(), &NoEvidence, request).gaps, []);
}

#[test]
fn fixes_are_ops_the_engine_takes() {
    let report = agent_report(&NoEvidence);
    let fixes = report
        .checks
        .iter()
        .filter_map(|check| check.finding.fix.as_ref());
    for fix in fixes {
        let ops: Value = fix.ops.iter().map(uncut_model::Op::to_value).collect();
        assert_eq!(uncut_model::validate_ops(&ops), [], "{}", fix.summary);
    }
}
