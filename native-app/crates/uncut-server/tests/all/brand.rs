//! Brand kits, what a project takes from them, and the skills a project brings.

use std::fs;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};

use crate::support::sounds::{Source, say};
use crate::support::{Connection, Server, service};
use serde_json::{Value, json};
use uncut_protocol::{BrandGet, Nothing, PluginsAddComponent, WhichPlugin, call};
use uncut_scene::Fonts;

const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 80 20"><path fill="#0a7cff" d="M0 0h80v20H0z"/></svg>"##;
const PAGE: &str = r##"<html><head><title>Acme</title>
<meta name="description" content="Rockets for everyone.">
<meta name="theme-color" content="#0a7cff">
<link rel="icon" href="/icon.svg">
<style>@font-face { font-family: "Space Grotesk"; src: url(/fonts/grotesk.woff2) format("woff2") }
:root { --accent: #ff5a1f } h1 { font-family: "Space Grotesk", sans-serif; color: #ff5a1f }</style>
</head><body><img class="logo" src="/acme-logo.svg" alt="Acme"></body></html>"##;

fn font() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/DMMono-Regular.ttf")
}

/// Its name is taken out, as many sites do.
const WEB_FONT: &[u8] = include_bytes!("../../../uncut-scene/tests/fonts/nameless.woff2");

fn kit(changes: Value) -> Value {
    let mut kit = json!({ "id": "acme", "name": "Acme", "scope": "global" });
    for (key, value) in changes.as_object().unwrap() {
        kit[key] = value.clone();
    }
    json!({ "kit": kit })
}

fn used(project: &Path) -> Vec<String> {
    let entries = fs::read_dir(project.join("brand/used"));
    let names = entries.into_iter().flatten().flatten();
    let mut names: Vec<_> = names
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_kit_from_a_folder_goes_into_the_project_that_uses_it() {
    let server = Server::start();
    let mut client = server.connect();
    let project = server.film(&mut client);
    let press = server.work().join("press");
    fs::create_dir(&press).unwrap();
    fs::write(press.join("acme-dark.svg"), LOGO).unwrap();
    fs::copy(font(), press.join("Acme Mono.ttf")).unwrap();
    fs::write(press.join("notes.txt"), "not of the kit").unwrap();

    client.ok("brand.saveKit", kit(json!({})));
    let asked = json!({ "kit": "acme", "scope": "global", "source": press });
    let imported = client.ok("brand.import", asked);
    let files = imported["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{imported}");
    let of = |kind: &str| files.iter().find(|file| file["kind"] == kind).unwrap();
    assert_eq!(of("logo")["slot"], "dark");
    assert_eq!(of("font")["family"], "DM Mono");

    let whole = kit(json!({
        "colors": [{ "hex": "#0A7CFF", "role": "accent" }],
        "logos": { "dark": of("logo")["name"] },
        "fonts": [{ "family": "DM Mono", "role": "headline", "file": of("font")["name"] }],
    }));
    client.ok("brand.saveKit", whole);
    let state = client.ok(
        "brand.setActive",
        json!({ "kit": "acme", "skills": ["launch"] }),
    );
    assert_eq!(state["active"]["kit"], "acme");
    assert_eq!(state["kits"][0]["colors"][0]["hex"], "#0a7cff");
    let names = used(&project);
    assert!(names.contains(&"logo-dark.svg".to_string()), "{names:?}");
    assert!(names.iter().any(|name| name.ends_with(".ttf")), "{names:?}");

    let gone = client.ok(
        "brand.deleteKit",
        json!({ "id": "acme", "scope": "global" }),
    );
    assert_eq!(gone["kits"], json!([]));
    assert!(used(&project).is_empty());
}

#[test]
fn a_web_page_gives_a_kit_its_logo_colours_and_words() {
    let site = Source::new(|asked, stream| match asked.path() {
        "/" => say(
            stream,
            200,
            &[("content-type", "text/html")],
            PAGE.as_bytes(),
        ),
        "/acme-logo.svg" | "/icon.svg" => say(
            stream,
            200,
            &[("content-type", "image/svg+xml")],
            LOGO.as_bytes(),
        ),
        "/fonts/grotesk.woff2" => say(stream, 200, &[("content-type", "font/woff2")], WEB_FONT),
        _ => say(stream, 404, &[], b""),
    });
    let places = site.places();
    let server = Server::start_with(|_, mut options| {
        options.sound_places = places;
        options
    });
    let mut client = server.connect();
    let project = server.film(&mut client);
    client.ok("brand.saveKit", kit(json!({})));
    let asked = json!({ "kit": "acme", "scope": "global", "source": site.address });
    let imported = client.ok("brand.import", asked);

    let slots = imported["files"].as_array().unwrap().iter();
    let slots: Vec<_> = slots.map(|file| file["slot"].clone()).collect();
    assert!(slots.contains(&json!("mark")), "{imported}");
    assert!(slots.contains(&json!("light")), "{imported}");
    let page = &imported["page"];
    assert_eq!(page["about"], "Rockets for everyone.");
    assert_eq!(page["fonts"], json!(["Space Grotesk"]));
    let colours = page["colors"].as_array().unwrap();
    let has = |hex: &str| colours.iter().any(|colour| colour["hex"] == hex);
    assert!(has("#0a7cff") && has("#ff5a1f"), "{page}");

    let files = imported["files"].as_array().unwrap();
    let font = files.iter().find(|file| file["kind"] == "font").unwrap();
    assert_eq!(font["family"], "Space Grotesk");
    let fonts = json!([{ "family": "Space Grotesk", "role": "headline", "file": font["name"] }]);
    client.ok("brand.saveKit", kit(json!({ "fonts": fonts })));
    client.ok("brand.setActive", json!({ "kit": "acme", "skills": [] }));
    let fonts: Vec<_> = used(&project)
        .iter()
        .map(|name| project.join("brand/used").join(name))
        .collect();
    assert!(Fonts::load(&fonts).has("Space Grotesk"), "{fonts:?}");
}

#[test]
fn a_damaged_font_is_refused_in_plain_words() {
    let server = Server::start();
    let mut client = server.connect();
    client.ok("brand.saveKit", kit(json!({})));
    let file = server.work().join("Acme.woff2");
    fs::write(&file, &WEB_FONT[..WEB_FONT.len() / 2]).unwrap();
    let asked = json!({ "kit": "acme", "scope": "global", "source": file });
    let refused = client.error("brand.import", asked);
    assert!(
        refused
            .to_string()
            .contains("Acme.woff2: the font file is damaged."),
        "{refused}"
    );
}

fn asked(client: &mut Connection) -> Value {
    client.ok("brand.get", json!({}))["projectSkillsAsk"].clone()
}

#[test]
fn skills_of_a_project_load_after_a_yes_and_ask_again_when_a_file_changes() {
    let server = Server::start();
    let mut client = server.connect();
    let home = server.work().join("home");
    fs::create_dir_all(&home).unwrap();
    let asked_for = json!({ "parentDir": home, "name": "Film" });
    client.ok("project.create", asked_for);
    let project = home.join("Film.uncut");
    let skill = project.join(".claude/skills/launch");
    fs::create_dir_all(&skill).unwrap();
    let text = "---\nname: launch\ndescription: How we launch.\n---\nCut it fast.\n";
    fs::write(skill.join("SKILL.md"), text).unwrap();
    std::os::unix::fs::symlink("/etc/hosts", skill.join("hosts")).unwrap();

    let ask = asked(&mut client);
    assert_eq!(ask["names"], json!(["launch"]), "{ask}");
    let shown = &ask["skills"][0];
    assert_eq!(shown["description"], "How we launch.");
    assert_eq!(shown["files"][0]["path"], "SKILL.md");
    assert_eq!(shown["leftOut"], json!(["hosts"]));

    let answer = json!({ "key": ask["key"], "load": true });
    let state = client.ok("brand.trustProjectSkills", answer.clone());
    assert!(state.get("projectSkillsAsk").is_none(), "{state}");
    let loaded = state["claudeSkills"].as_array().unwrap();
    assert!(
        loaded.iter().any(|skill| skill["name"] == "launch"),
        "{state}"
    );

    fs::write(skill.join("run.sh"), "echo hello").unwrap();
    let again = asked(&mut client);
    assert_ne!(again["key"], ask["key"]);
    let refused = client.error("brand.trustProjectSkills", answer);
    assert!(refused.to_string().contains("changed"), "{refused}");
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn without_a_runtime<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    loop {
        match work.as_mut().poll(&mut Context::from_waker(&waker)) {
            Poll::Ready(done) => return done,
            Poll::Pending => thread::park(),
        }
    }
}

#[test]
fn the_window_can_ask_for_the_brand_before_anything_else() {
    let folder = tempfile::tempdir().unwrap();
    let service = service(folder.path());
    let client = service.client();
    let state = without_a_runtime(call::<BrandGet>(&client, Nothing {})).unwrap();
    assert!(state.kits.is_empty());
}

#[test]
fn the_window_can_ask_for_a_component_before_anything_else() {
    let folder = tempfile::tempdir().unwrap();
    let service = service(folder.path());
    let client = service.client();
    let which = WhichPlugin {
        id: "no.such".into(),
    };
    let added = without_a_runtime(call::<PluginsAddComponent>(&client, which));
    assert!(added.is_err());
}
