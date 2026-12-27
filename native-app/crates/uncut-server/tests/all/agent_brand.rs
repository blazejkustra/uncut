//! What an agent reads of a brand kit, and what it may write into one.

use std::fs;

use serde_json::{Value, json};

use crate::support::talk::{Talk, call};

fn logo(colour: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 20"><path fill="{colour}" d="M0 0h80v20H0z"/></svg>"#
    )
}

fn background(hex: &str) -> Value {
    json!([{ "hex": hex, "role": "background" }])
}

/// The colour in a corner and in the middle.
fn corner_and_middle(picture: &[u8]) -> ([u8; 3], [u8; 3]) {
    let picture = image::load_from_memory_with_format(picture, image::ImageFormat::Png)
        .unwrap()
        .to_rgb8();
    assert_eq!(picture.dimensions(), (640, 360));
    (picture.get_pixel(4, 4).0, picture.get_pixel(320, 180).0)
}

#[test]
fn an_agent_makes_a_kit_from_a_folder_and_sees_every_logo_on_its_backdrop() {
    let write = json!({ "name": "Acme", "import": "<scratch>/press", "tone": "Dry", "colors": background("#0B1D3A") });
    let secret = json!({ "kit": "acme", "logos": { "light": "~/.ssh/id_rsa" } });
    let mut talk = Talk::new(
        &json!([[
            call("brand_read", json!({})),
            call("brand_write", write),
            call("brand_read", json!({})),
            call("brand_read", json!({ "file": "acme-icon.png" })),
            call("brand_write", secret),
        ]]),
        &[],
    );
    let press = talk.server.work().join("press");
    fs::create_dir(&press).unwrap();
    fs::write(press.join("acme.svg"), logo("#ff0000")).unwrap();
    fs::write(press.join("acme-dark.svg"), logo("#00ff00")).unwrap();
    let icon = image::RgbImage::from_pixel(64, 64, image::Rgb([0, 0, 255]));
    icon.save(press.join("acme-icon.png")).unwrap();
    talk.turn(
        &json!({ "prompt": "Save the brand in <scratch>/press", "access": "auto" }),
        true,
    );
    let answers = talk.answers();
    let nothing = answers[0].expect_ok().json();
    assert_eq!(
        (&nothing["kit"], &nothing["kits"]),
        (&Value::Null, &json!([]))
    );
    let saved = answers[1].expect_ok().json();
    assert_eq!(saved["note"], "It's now this project's kit.", "{saved}");
    let kit = answers[2].expect_ok();
    assert!(
        kit.text.contains("Tone: Dry") && kit.text.contains("#0b1d3a background"),
        "{}",
        kit.text
    );
    let seen: Vec<_> = kit
        .pictures
        .iter()
        .map(|it| corner_and_middle(it))
        .collect();
    let (red, green, blue) = ([255, 0, 0], [0, 255, 0], [0, 0, 255]);
    assert_eq!(
        seen,
        [([0xff; 3], red), ([0x11; 3], green), ([0x80; 3], blue)]
    );
    let icon = answers[3].expect_ok();
    assert_eq!(corner_and_middle(&icon.pictures[0]), ([0x80; 3], blue));
    answers[4].expect_refused("Couldn't bring in the light logo");
}

#[test]
fn colours_that_a_kit_had_change_only_with_a_yes() {
    let write = |more: Value| {
        let mut asked = json!({ "kit": "acme", "tone": "Loud" });
        let fields = asked.as_object_mut().unwrap();
        fields.extend(more.as_object().unwrap().clone());
        call("brand_write", asked)
    };
    let change = write(json!({ "colors": background("#ffffff") }));
    let start = json!({ "name": "Acme", "colors": background("#000000") });
    let plan = json!([[call("brand_write", start), change], [change]]);
    let mut talk = Talk::new(&plan, &[]);
    let colour = |talk: &mut Talk| {
        let state = talk.client.ok("brand.get", json!({}));
        let kit = &state["kits"][0];
        assert_eq!(kit["tone"], "Loud");
        kit["colors"][0]["hex"].clone()
    };
    talk.turn(&json!({ "prompt": "Make it white" }), false);
    assert_eq!(colour(&mut talk), "#000000");
    let told = talk.answers()[1].expect_ok().json();
    let note = told["notes"][0].as_str().unwrap();
    assert!(note.contains("kept the kit as it is"), "{note}");
    talk.turn(&json!({ "prompt": "Do make it white" }), true);
    assert_eq!(colour(&mut talk), "#ffffff");
}
