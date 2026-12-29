//! Which text is the last one, and what counts as one text.

use serde_json::{Value, json};
use uncut_checks::{NoEvidence, Request, run};
use uncut_model::{JsonField, Project};

fn text(id: &str, words: &str, (start, duration): (u32, u32), group: Option<&str>) -> Value {
    json!({ "id": id, "type": "text", "text": words, "start": start, "duration": duration, "group": group })
}

fn found(texts: &[Value], card_frames: u32) -> Vec<(String, String)> {
    let card = json!({
        "id": "card", "type": "component", "component": "component.end-card", "start": 300,
        "duration": card_frames, "props": { "title": "Try Uncut" },
    });
    let shot = json!({ "id": "shot", "type": "clip", "media": "cam", "duration": 300 });
    let tracks = texts.iter().enumerate().map(|(index, text)| {
        let mut text = text.clone();
        text.as_object_mut()
            .unwrap()
            .retain(|_, value| !value.is_null());
        json!({ "id": format!("t{index}"), "kind": "text", "name": "Text", "items": [text] })
    });
    let mut tracks: Vec<_> = tracks.collect();
    tracks.push(
        json!({ "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [shot] }),
    );
    tracks.push(json!({ "id": "over", "kind": "video", "name": "Over", "items": [card] }));
    let project = json!({
        "format": "uncut/0", "name": "Film",
        "canvas": { "width": 1920, "height": 1080, "fps": 30 },
        "media": [{ "id": "cam", "kind": "video", "name": "cam.mp4", "path": "media/cam.mp4" }],
        "tracks": tracks,
    });
    let project = Project::from_value(project).expect("a project");
    let report = run(&project, &NoEvidence, Request::default());
    let rules = ["last-text-hold", "crowded-text", "text-read-time"];
    let of_texts = report
        .checks
        .into_iter()
        .filter(|check| rules.contains(&check.rule.as_str()));
    of_texts
        .map(|check| (check.finding.key, check.finding.message))
        .collect()
}

#[test]
fn an_end_card_is_the_last_text_and_a_kicker_with_its_title_is_one() {
    let step = [text("step", "Step 4", (200, 78), None)];
    assert_eq!(found(&step, 120), []);
    let short = found(&step, 60);
    let says = "The last text, \"End card: Try Uncut\", holds for 2.0 s; give the closing line at least 3 s.";
    assert_eq!(short, [("last-text-hold:card".to_owned(), says.to_owned())]);

    let (kicker, title) = ("How it works", "Record, cut, export");
    let look = |group: Option<&str>| {
        let label = text("label", "On a Mac", (0, 120), None);
        [
            text("kicker", kicker, (0, 120), group),
            text("title", title, (0, 120), group),
            label,
        ]
    };
    assert_eq!(found(&look(Some("opening")), 120), []);
    assert_eq!(found(&look(None), 120).len(), 1, "three texts of their own");
    let quick = [
        text("kicker", kicker, (0, 45), Some("opening")),
        text("title", title, (0, 45), Some("opening")),
    ];
    assert_eq!(found(&quick, 120).len(), 1);
}
