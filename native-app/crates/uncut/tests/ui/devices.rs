//! The agent shows footage on a phone.

use serde_json::{Value, json};

use crate::real::import;
use crate::studio::{Studio, edit, is_idle, last, read, ready, say, until};

#[test]
fn the_agent_puts_footage_on_the_screen_of_a_phone_as_one_edit() {
    let frame = |media: &str| json!({ "op": "insert_device_frame", "media": media, "device": "phone", "start": 0, "duration": 90 });
    let mut wrong = frame("m-shot");
    wrong["width"] = json!(400);
    let plan = json!([[
        read(),
        edit("Put the clip on a phone", &[wrong]),
        edit("Put the clip on a phone", &[frame("m-shot")]),
        { "text": "It is on a phone now." },
    ]]);
    let studio = Studio::new(&plan);
    let clip = studio.place.clip("shot.mp4", 4);
    let mut app = studio.open();
    ready(&mut app);
    import(&mut app, &[&clip]);
    say(&mut app, "Show my clip on a phone");
    let state = until(&mut app, "the end", |state| {
        is_idle(state) && state["chat"]["turns"][0]["status"] == "Done"
    });
    let results = studio.results();
    let refusal = results[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        refusal.contains("width") && refusal.contains("device?"),
        "{refusal}"
    );
    let saved = studio.place.saved();
    let tracks = saved["tracks"].as_array().unwrap().iter();
    let items: Vec<&Value> = tracks
        .flat_map(|it| it["items"].as_array().unwrap())
        .collect();
    let frame = items
        .iter()
        .find(|it| it["component"] == "component.device-frame");
    let screen = items.iter().find(|it| it["media"] == "m-shot");
    let (frame, screen) = (&frame.unwrap()["transform"], &screen.unwrap()["transform"]);
    let number = |place: &Value, key: &str| place[key].as_f64().unwrap();
    assert!(number(screen, "x") > number(frame, "x") && number(screen, "w") < number(frame, "w"));
    app.wait();
    app.picture("agent-phone");
    app.press("Undo");
    app.until("without a phone", |_| {
        let saved = studio.place.saved().to_string();
        !saved.contains("component.device-frame") && !saved.contains("\"media\":\"m-shot\"")
    });
    assert_eq!(last(&state)["prompt"], "Show my clip on a phone");
}
