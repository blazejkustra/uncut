//! A check without its evidence says so.

use std::collections::HashSet;

use serde_json::{Value, json};
use uncut_checks::{
    BrandPalette, Evidence, GraphicFonts, Machine, Missing, NoEvidence, Report, Request, RuleSet,
    StandIn, run,
};
use uncut_model::{Id, JsonField, Project};

struct Known {
    speech: HashSet<Id>,
    unheard: HashSet<Id>,
    brand: BrandPalette,
}

impl Evidence for Known {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        Some(&self.speech)
    }

    fn unheard_media(&self) -> Option<&HashSet<Id>> {
        Some(&self.unheard)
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
        unheard: HashSet::new(),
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

struct NoEmojiFont;

impl Evidence for NoEmojiFont {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        None
    }

    fn brand(&self) -> Option<Option<&BrandPalette>> {
        None
    }

    fn has_font(&self, _family: &str) -> Option<bool> {
        Some(true)
    }

    fn lacks_emoji(&self, words: &str) -> bool {
        words.contains('🔥')
    }

    fn graphic_fonts(&self, _src: &str) -> Option<GraphicFonts> {
        None
    }
}

#[test]
fn emoji_without_a_font_are_one_finding_with_every_item() {
    let title = |id: &str, text: &str, start: i32| json!({ "id": id, "type": "text", "text": text, "start": start, "duration": 60 });
    let sticker = json!({
        "id": "fire", "type": "component", "component": "component.sticker",
        "props": { "emoji": "🔥" }, "start": 90, "duration": 60,
    });
    let titles = [title("hot", "Hot 🔥", 30), title("cold", "Cold", 120)];
    let film = json!({
        "format": "uncut/0",
        "name": "Film",
        "canvas": { "width": 1080, "height": 1350, "fps": 30 },
        "media": [],
        "tracks": [
            { "id": "over", "kind": "video", "name": "Over", "items": [sticker] },
            { "id": "words", "kind": "text", "name": "Words", "items": titles },
        ],
    });
    let film = Project::from_value(film).expect("a project");
    let request = Request {
        rules: RuleSet::Agent,
        ..Request::default()
    };
    let report = run(&film, &NoEmojiFont, request);
    let mut fonts = report
        .checks
        .iter()
        .filter(|check| check.rule == "font-missing");
    let finding = &fonts.next().unwrap().finding;
    assert_eq!(finding.items.as_deref().unwrap(), ["fire", "hot"]);
    assert_eq!(finding.frame, Some(30.0));
    assert!(fonts.next().is_none());
}

struct LatinFonts;

impl Evidence for LatinFonts {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        None
    }

    fn brand(&self) -> Option<Option<&BrandPalette>> {
        None
    }

    fn has_font(&self, _family: &str) -> Option<bool> {
        Some(true)
    }

    fn stand_ins(&self, _font: Option<&str>, words: &str) -> Vec<StandIn> {
        assert_eq!(words, "Привет");
        vec![StandIn {
            lacking: "DM Sans".to_owned(),
            family: Some("Helvetica".to_owned()),
            letters: ["П", "р", "и", "в", "е", "т"].map(str::to_owned).to_vec(),
        }]
    }

    fn graphic_fonts(&self, _src: &str) -> Option<GraphicFonts> {
        None
    }
}

#[test]
fn a_language_whose_letters_the_font_lacks_names_the_one_that_stands_in() {
    let captions = json!({
        "id": "words", "type": "captions", "start": 0, "duration": 60, "source": "cam",
        "words": [
            { "text": "Hello", "start": 0, "end": 0.5 },
            { "text": "there.", "start": 0.5, "end": 1 },
        ],
        "translations": [{
            "language": "ru",
            "cards": [{ "from": 0, "to": 1, "text": "Привет Привет", "original": "Hello there." }],
        }],
        "shown": ["spoken", "ru"],
    });
    let film = json!({
        "format": "uncut/0",
        "name": "Film",
        "canvas": { "width": 1080, "height": 1350, "fps": 30 },
        "media": [{ "id": "cam", "kind": "video", "name": "cam.mp4", "path": "media/cam.mp4",
            "probe": { "frames": 60, "fps": 30, "hasAudio": true } }],
        "tracks": [{ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [
            { "id": "a", "type": "clip", "media": "cam", "in": 0, "duration": 60 }] },
            { "id": "text", "kind": "text", "name": "Text", "items": [captions] }],
    });
    let film = Project::from_value(film).expect("a project");
    let request = Request {
        rules: RuleSet::Agent,
        ..Request::default()
    };
    let report = run(&film, &LatinFonts, request);
    let mut fonts = report
        .checks
        .iter()
        .filter(|check| check.rule == "font-missing");
    let finding = &fonts.next().unwrap().finding;
    assert_eq!(
        finding.message,
        "The Russian captions have letters that DM Sans lacks (П р и в е т): Helvetica stands in for them."
    );
    assert_eq!(finding.items.as_deref().unwrap(), ["words"]);
    assert!(fonts.next().is_none());
}

struct Linux;

impl Evidence for Linux {
    fn speech_media(&self) -> Option<&HashSet<Id>> {
        None
    }

    fn brand(&self) -> Option<Option<&BrandPalette>> {
        None
    }

    fn has_font(&self, family: &str) -> Option<bool> {
        Some(family == "Inter")
    }

    fn machine(&self) -> Option<Machine> {
        Some(Machine {
            name: "the server",
            has_system_fonts: false,
        })
    }

    fn graphic_fonts(&self, _src: &str) -> Option<GraphicFonts> {
        None
    }
}

#[test]
fn without_the_macs_fonts_an_older_project_hears_what_is_used_instead() {
    let messages = |looks: u32, rule: &str| {
        let title = |id: &str, start: u32, style: serde_json::Value| json!({ "id": id, "type": "text", "text": id, "start": start, "duration": 30, "style": style });
        let titles = [
            title("one", 0, json!({ "preset": "text.title" })),
            title("two", 30, json!({ "preset": "text.mono-label" })),
            title("three", 60, json!({ "font": "Avenir" })),
            title("four", 90, json!({ "font": "Inter" })),
        ];
        let film = json!({
            "format": "uncut/0", "name": "Film", "textLooks": looks, "media": [],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "tracks": [
                { "id": "main", "kind": "video", "name": "Main", "role": "main", "items": [] },
                { "id": "words", "kind": "text", "name": "Words", "items": titles },
            ],
        });
        let film = Project::from_value(film).expect("a project");
        let request = Request {
            rules: RuleSet::Agent,
            ..Request::default()
        };
        let checks = run(&film, &Linux, request).checks.into_iter();
        let found = checks.filter(|check| check.rule == rule);
        let messages: Vec<_> = found.map(|check| check.finding.message).collect();
        messages
    };
    let avenir = "\"three\" asks for the font \"Avenir\", which isn't bundled, in the brand kit or installed on the server: it falls back to Inter.";
    let system = "2 texts are set in the Mac's system font, which the server doesn't have: Inter and JetBrains Mono are used instead, so lines can break at other words.";
    assert_eq!(messages(1, "font-missing"), [avenir, system]);
    assert_eq!(messages(2, "font-missing"), [avenir]);
    let faces = "Text uses 2 typefaces (DM Sans and Avenir); one family with a real size scale looks designed.";
    for looks in [1, 2] {
        assert_eq!(
            messages(looks, "one-typeface"),
            [faces],
            "Inter is no third"
        );
    }
}

#[test]
fn the_editor_asks_only_about_speech() {
    let report = run(&film(), &NoEvidence, Request::default());
    let missing: Vec<_> = report.gaps.iter().map(|gap| &gap.missing).collect();
    assert_eq!(missing, [&Missing::SpeechMedia]);
}

#[test]
fn a_sound_nobody_has_heard_is_a_gap_of_the_sound_rule() {
    let mut film = film();
    let plain = json!({ "id": "audio-2", "kind": "audio", "name": "Audio 2", "items": [
        { "id": "take", "type": "audio", "media": "rec", "start": 0, "duration": 250 },
    ] });
    let rec =
        json!({ "id": "rec", "kind": "audio", "name": "REC_0012.wav", "path": "media/rec.wav" });
    let mut value = film.to_value();
    value["tracks"].as_array_mut().unwrap().push(plain);
    value["media"].as_array_mut().unwrap().push(rec);
    film = Project::from_value(value).unwrap();
    let rules = |evidence: &dyn Evidence| {
        let report = run(&film, evidence, Request::default());
        let gaps = report
            .gaps
            .into_iter()
            .filter(|gap| gap.missing == Missing::SpeechMedia);
        gaps.map(|gap| gap.rule).collect::<Vec<_>>()
    };
    assert_eq!(rules(&NoEvidence), ["music-ducking", "sound"]);
    let mut half = Known {
        speech: HashSet::from(["cam".to_owned()]),
        unheard: HashSet::from(["rec".to_owned()]),
        brand: BrandPalette::default(),
    };
    assert_eq!(rules(&half), ["music-ducking", "sound"]);
    half.unheard.clear();
    assert!(rules(&half).is_empty());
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
