//! The generators of plugins: ElevenLabs, whose work Uncut does itself, and one with a program,
//! which asks through Uncut and never has the key.

mod support;

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::body::Body;
use axum::http::Response;
use serde_json::{Value, json};
use support::bench::{Bench, EVERY, KEY};
use support::service::{Asked, Service, answer, json_answer, redirect};
use support::{Home, allow, write_manifest};
use tokio_util::sync::CancellationToken;
use uncut_plugins::Call;
use uncut_plugins::generators::{GRANT, GenerateReason, Grant, OpenGrant};
use uncut_protocol::{GenerateKind, GeneratorInfo, KeyProvider, WhichChoices};

const SOUND: &[u8] = b"ID3sound";
const GEORGE: &str = "JBFqnCBsd6RMkjVDRZzb";
const SARAH: &str = "EXAVITQu4vr4xnSDxMaL";
const VOICEOVER: &str = "generate.elevenlabs.voiceover";
const MUSIC: &str = "generate.elevenlabs.music";
const FETCHER: &str = "test.fetcher";

fn elevenlabs(asked: &Asked) -> Response<Body> {
    if let Some(query) = asked.path.strip_prefix("/v2/voices?") {
        let search = query
            .split('&')
            .find_map(|pair| pair.strip_prefix("search="));
        let voices = [
            (GEORGE, "George - Warm, Captivating Storyteller", "premade"),
            (SARAH, "Sarah - Mature, Reassuring, Confident", "premade"),
            (
                "NOpBlnGInO9m6vDvFkFC",
                "Grandpa Spuds Oxley",
                "professional",
            ),
        ];
        let is_found = |name: &str| {
            search.is_none_or(|search| name.to_lowercase().contains(&search.to_lowercase()))
        };
        let voices = voices.iter().filter(|(_, name, _)| is_found(name));
        let voices: Vec<_> = voices
            .map(|(id, name, category)| json!({ "voice_id": id, "name": name, "category": category }))
            .collect();
        return json_answer(200, &json!({ "voices": voices, "has_more": false }));
    }
    answer(200, "audio/mpeg", SOUND)
}

fn find<'a>(generators: &'a [GeneratorInfo], id: &str) -> &'a GeneratorInfo {
    generators
        .iter()
        .find(|generator| generator.id == id)
        .unwrap()
}

fn voice() -> WhichChoices {
    WhichChoices {
        generator: VOICEOVER.into(),
        option: "voice".into(),
    }
}

#[tokio::test]
async fn elevenlabs_is_listed_with_its_options_and_waits_for_the_key() {
    let service = Service::new(elevenlabs).await;
    let bench = Bench::new(service.addresses()).await;
    bench
        .generators
        .keys()
        .remove(KeyProvider::ElevenLabs)
        .await
        .unwrap();
    let listed = bench.generators.list().await;
    let voiceover = find(&listed, VOICEOVER);
    assert_eq!(
        voiceover.needs.as_deref(),
        Some("Needs your ElevenLabs key")
    );
    assert!(!voiceover.ready);
    assert_eq!(voiceover.kinds, [GenerateKind::Audio]);
    assert_eq!(voiceover.prompt_label.as_deref(), Some("Script"));
    let options = voiceover.options.as_ref().unwrap();
    let options: Vec<_> = options
        .iter()
        .map(|one| (one.id.as_str(), one.dynamic))
        .collect();
    assert_eq!(
        options,
        [
            ("voice", Some(true)),
            ("model", None),
            ("speed", None),
            ("stability", None),
            ("similarity", None),
        ]
    );
    let music = serde_json::to_value(find(&listed, MUSIC)).unwrap();
    assert_eq!(music["seconds"], json!([30.0, 60.0, 120.0, 180.0]));
    assert_eq!(music["price"], json!({ "unit": "second", "usd": 0.0025 }));
    assert_eq!(
        music["plugin"],
        json!({ "id": "uncut.elevenlabs", "name": "ElevenLabs" })
    );
    let refusal = bench.generators.choices(&voice()).await.unwrap_err();
    assert_eq!(refusal.reason, GenerateReason::NeedsKey);
    bench
        .generators
        .keys()
        .set(KeyProvider::ElevenLabs, KEY.into())
        .await
        .unwrap();
    assert!(find(&bench.generators.list().await, VOICEOVER).ready);
    assert!(service.asked().is_empty(), "looking asks nobody");
}

#[tokio::test]
async fn the_voices_are_those_of_the_account() {
    let service = Service::new(elevenlabs).await;
    let bench = Bench::new(service.addresses()).await;
    let choices = bench.generators.choices(&voice()).await.unwrap();
    assert_eq!(
        serde_json::to_value(choices).unwrap(),
        json!([
            { "value": GEORGE, "label": "George, Warm, Captivating Storyteller" },
            { "value": SARAH, "label": "Sarah, Mature, Reassuring, Confident" },
            { "value": "NOpBlnGInO9m6vDvFkFC", "label": "Grandpa Spuds Oxley (professional)" },
        ])
    );
    assert_eq!(service.last().header("xi-api-key"), Some(KEY));
    let model = WhichChoices {
        option: "model".into(),
        ..voice()
    };
    let models = bench.generators.choices(&model).await.unwrap();
    let models: Vec<_> = models.iter().map(|model| model.value.as_str()).collect();
    assert_eq!(
        models,
        [
            "eleven_multilingual_v2",
            "eleven_v3",
            "eleven_v4",
            "eleven_flash_v2_5"
        ]
    );
    assert_eq!(service.asked().len(), 1);
}

#[tokio::test]
async fn options_are_checked_before_anything_is_sent() {
    let service = Service::new(elevenlabs).await;
    let bench = Bench::new(service.addresses()).await;
    for (changes, words) in [
        (
            json!({ "options": { "model": "eleven_v9" } }),
            "model must be one of eleven_multilingual_v2, eleven_v3, eleven_v4, eleven_flash_v2_5.",
        ),
        (
            json!({ "options": { "mood": "happy" } }),
            "Voiceover has no option mood; its options are voice, model, speed, stability, similarity.",
        ),
        (
            json!({ "seconds": 5 }),
            "Voiceover takes no length (seconds).",
        ),
        (
            json!({ "generator": MUSIC, "seconds": 10 }),
            "seconds must be from 30 to 180.",
        ),
        (
            json!({ "generator": MUSIC, "options": { "instrumental": "yes" } }),
            "instrumental is true or false.",
        ),
    ] {
        let asked = support::changed(json!({ "generator": VOICEOVER, "prompt": "Hi." }), changes);
        assert_eq!(bench.make(asked).await.err().unwrap().message, words);
    }
    assert!(service.asked().is_empty());
}

#[tokio::test]
async fn a_voiceover_is_read_by_the_chosen_voice() {
    let service = Service::new(elevenlabs).await;
    let bench = Bench::new(service.addresses()).await;
    let script = "Welcome back. Today we build a tiny app.";
    let options = json!({
        "voice": "Sarah", "model": "eleven_flash_v2_5", "speed": "1.1", "stability": "0.25", "similarity": "0.75",
    });
    let asked = json!({ "generator": VOICEOVER, "prompt": script, "options": options });
    let made = bench.make(asked).await.unwrap();
    assert_eq!(
        (made.model.as_str(), made.cost),
        ("eleven_flash_v2_5", 0.002)
    );
    assert_eq!(fs::read(made.file.path()).unwrap(), SOUND);
    let sent = service.last();
    assert_eq!(
        sent.path,
        format!("/v1/text-to-speech/{SARAH}?output_format=mp3_44100_128")
    );
    assert_eq!(sent.header("xi-api-key"), Some(KEY));
    assert_eq!(
        sent.json(),
        json!({
            "text": script,
            "model_id": "eleven_flash_v2_5",
            "voice_settings": { "speed": 1.1, "stability": 0.25, "similarity_boost": 0.75 },
        })
    );
    assert_eq!(
        bench.sent.load(Ordering::Relaxed),
        1,
        "looking for a voice costs nothing"
    );
    let unknown =
        json!({ "generator": VOICEOVER, "prompt": "Nope.", "options": { "voice": "Zelda" } });
    drop(made);
    assert_eq!(
        bench.refusal(unknown).await,
        "There's no voice \"Zelda\" in your ElevenLabs voices. Some of them: George, Sarah, Grandpa Spuds Oxley."
    );
    assert_eq!(bench.sent.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn a_voice_id_in_an_answer_leads_nowhere_else() {
    let service = Service::new(|asked| {
        if asked.path.starts_with("/v2/voices") {
            let voice = json!({ "voice_id": "../../v1/user", "name": "Zoe" });
            return json_answer(200, &json!({ "voices": [voice] }));
        }
        answer(200, "audio/mpeg", SOUND)
    })
    .await;
    let bench = Bench::new(service.addresses()).await;
    let asked = json!({ "generator": VOICEOVER, "prompt": "Hi.", "options": { "voice": "Zoe" } });
    let refusal = bench.refusal(asked).await;
    assert!(refusal.starts_with("There's no voice \"Zoe\""), "{refusal}");
}

#[tokio::test]
async fn music_has_a_length_and_a_refusal_says_why() {
    let service = Service::new(elevenlabs).await;
    let bench = Bench::new(service.addresses()).await;
    let asked = json!({ "generator": MUSIC, "prompt": "Warm lo-fi beat", "seconds": 60, "options": { "instrumental": true } });
    let made = bench.make(asked.clone()).await.unwrap();
    assert_eq!((made.model.as_str(), made.cost), ("music_v1", 0.15));
    assert_eq!(service.last().path, "/v1/music?output_format=mp3_44100_128");
    assert_eq!(
        service.last().json(),
        json!({
            "prompt": "Warm lo-fi beat", "music_length_ms": 60000, "model_id": "music_v1", "force_instrumental": true,
        })
    );
    drop(made);
    service.answers(|_| {
        let message = "Music is available on paid plans.";
        json_answer(
            402,
            &json!({ "detail": { "status": "paid_plan_required", "message": message } }),
        )
    });
    assert_eq!(
        bench.refusal(asked).await,
        "ElevenLabs refused it for your plan (402): Music is available on paid plans."
    );
}

const PROGRAM: &str = r#"import { serve, text, failure } from "@uncut/plugin-sdk";
serve({ manifest: new URL("./uncut.module.json", import.meta.url), tools: {
  fetch: async (args, ctx) => {
    try { return text(JSON.stringify(await ctx.fetch(args.req))); } catch (e) { return failure(e.message); }
  },
  env: async () => text(JSON.stringify(process.env)),
  generate: async (args, ctx) => {
    const made = await ctx.fetch({ url: "/v1/music", method: "POST", body: JSON.stringify(args), save: "mp3" });
    if (args.prompt === "fail") return failure("It didn't work out.");
    return text(JSON.stringify(made));
  },
} });"#;

/// A plugin with a program that asks what it is told to ask.
async fn with_program(service: &Service) -> Bench {
    let home = Home::new();
    let folder = home.root.join("dev/fetcher");
    write_manifest(
        &folder,
        &json!({
            "manifest": "uncut.module/0",
            "id": FETCHER,
            "kind": "generator",
            "name": "Fetcher",
            "version": "0.1.0",
            "runtime": { "type": "process", "command": "node", "args": ["server.ts"], "timeoutSeconds": 20 },
            "capabilities": ["network", "api-key"],
            "generators": [{
                "id": "fetcher.tune", "name": "Tune", "media": "audio", "provider": "elevenlabs",
                "billing": "Billed to your credits", "price": { "unit": "character", "usd": 0.001 },
            }],
        }),
    );
    fs::write(folder.join("server.ts"), PROGRAM).unwrap();
    let plugins = home.plugins();
    allow(&plugins, FETCHER).await;
    Bench::with(home, plugins, service.addresses()).await
}

struct Granted {
    grant: OpenGrant,
    billed: Arc<AtomicU32>,
    cancel: CancellationToken,
}

fn grant(bench: &Bench, service: &Service, plugin: &str, out: Option<&Path>) -> Granted {
    let billed = Arc::new(AtomicU32::new(0));
    let (counted, cancel) = (Arc::clone(&billed), CancellationToken::new());
    let grant = Grant {
        plugin: plugin.into(),
        service: service
            .addresses()
            .service(KeyProvider::ElevenLabs)
            .unwrap(),
        key: uncut_store::Secret::new(KEY),
        cancel: cancel.clone(),
        out: out.map(Path::to_path_buf),
        sent: Arc::new(move || {
            counted.fetch_add(1, Ordering::Relaxed);
        }),
    };
    Granted {
        grant: bench.generators.grants().open(grant),
        billed,
        cancel,
    }
}

/// What the program got back, or the reason it was refused.
async fn fetch(bench: &Bench, request: Value, grant: Option<&Granted>) -> Result<Value, String> {
    let context =
        grant.map(|granted| (GRANT.to_string(), Value::from(granted.grant.token.clone())));
    let call = Call {
        tool: "fetch".into(),
        arguments: json!({ "req": request }),
        context: context.into_iter().collect(),
        ..Call::default()
    };
    let result = support::call_own(&bench.plugins, FETCHER, call).await;
    let said = result.said();
    assert!(!said.contains(KEY), "the key went to a plugin");
    if result.is_error {
        Err(said)
    } else {
        Ok(serde_json::from_str(&said).unwrap())
    }
}

fn echo(asked: &Asked) -> Response<Body> {
    if asked.path == "/echo" {
        let headers = asked
            .headers
            .iter()
            .map(|(name, value)| (name.to_string(), Value::from(value.to_str().unwrap())));
        let headers: serde_json::Map<_, _> = headers.collect();
        let key = asked.header("xi-api-key").unwrap_or_default();
        return json_answer(
            200,
            &json!({ "headers": headers, "said": format!("your key is {key}") }),
        );
    }
    answer(200, "audio/mpeg", SOUND)
}

#[tokio::test]
async fn a_program_asks_its_service_and_nobody_else() {
    let service = Service::new(echo).await;
    let elsewhere = Service::new(echo).await;
    let bench = with_program(&service).await;
    let refused = fetch(&bench, json!({ "url": "/echo" }), None)
        .await
        .unwrap_err();
    assert!(
        refused.contains("grant") || refused.contains("key"),
        "{refused}"
    );
    let of_other = grant(&bench, &service, "test.other", None);
    let refused = fetch(&bench, json!({ "url": "/echo" }), Some(&of_other))
        .await
        .unwrap_err();
    assert!(refused.contains("has no grant from Uncut"), "{refused}");
    let out = bench.home.root.join("result");
    let own = grant(&bench, &service, FETCHER, Some(&out));
    for url in [
        "https://example.com/v1/voices".to_string(),
        format!("{}/echo", elsewhere.address),
    ] {
        let refused = fetch(&bench, json!({ "url": url }), Some(&own))
            .await
            .unwrap_err();
        let words = format!(
            "Uncut sends your ElevenLabs key only to {}, not ",
            service.host()
        );
        assert!(refused.starts_with(&words), "{refused}");
    }
    assert!(elsewhere.asked().is_empty() && service.asked().is_empty());
}

#[tokio::test]
async fn the_key_is_added_by_uncut_and_taken_out_of_answers() {
    let service = Service::new(echo).await;
    let bench = with_program(&service).await;
    let own = grant(&bench, &service, FETCHER, None);
    let request = json!({ "url": "/echo", "headers": {
        "authorization": "Bearer stolen", "xi-api-key": "mine", "x-api-token": "t", "Cookie": "a=b",
        "accept": "application/json",
    }});
    let answer = fetch(&bench, request, Some(&own)).await.unwrap();
    assert_eq!(answer["status"], 200);
    let seen: Value = serde_json::from_str(answer["text"].as_str().unwrap()).unwrap();
    assert_eq!(seen["headers"]["xi-api-key"], "[key]");
    assert_eq!(seen["said"], "your key is [key]");
    assert_eq!(seen["headers"]["accept"], "application/json");
    for dropped in ["authorization", "x-api-token", "cookie"] {
        assert!(seen["headers"].get(dropped).is_none(), "{dropped}");
    }
    assert_eq!(service.last().header("xi-api-key"), Some(KEY));
}

#[tokio::test]
async fn a_program_is_not_sent_on_by_a_redirect() {
    let elsewhere = Service::new(echo).await;
    let to = format!("{}/echo", elsewhere.address);
    let service = Service::new(move |_| redirect(&to)).await;
    let bench = with_program(&service).await;
    let own = grant(&bench, &service, FETCHER, None);
    let answer = fetch(&bench, json!({ "url": "/echo" }), Some(&own))
        .await
        .unwrap();
    assert_eq!(answer["status"], 302);
    assert!(elsewhere.asked().is_empty());
}

#[tokio::test]
async fn one_file_a_call_and_nothing_after_it() {
    let service = Service::new(echo).await;
    let bench = with_program(&service).await;
    let out = bench.home.root.join("result");
    let own = grant(&bench, &service, FETCHER, Some(&out));
    let post = json!({ "url": "/v1/music", "method": "POST", "body": "{}", "save": "mp3" });
    let saved = fetch(&bench, post.clone(), Some(&own)).await.unwrap();
    assert_eq!(
        saved["file"],
        out.with_extension("mp3").display().to_string()
    );
    assert_eq!(saved["bytes"], SOUND.len());
    assert_eq!(own.billed.load(Ordering::Relaxed), 1);
    let refused = fetch(&bench, post.clone(), Some(&own)).await.unwrap_err();
    assert!(refused.contains("saved its file already"), "{refused}");
    let outside = support::changed(post.clone(), json!({ "save": "../x" }));
    let refused = fetch(&bench, outside, Some(&own)).await.unwrap_err();
    assert!(
        refused.contains("save is the file's extension"),
        "{refused}"
    );
    let reads_only = grant(&bench, &service, FETCHER, None);
    let refused = fetch(&bench, post.clone(), Some(&reads_only))
        .await
        .unwrap_err();
    assert!(refused.contains("may only read"), "{refused}");
    assert_eq!(service.asked().len(), 1);
    own.cancel.cancel();
    let refused = fetch(&bench, json!({ "url": "/echo" }), Some(&own))
        .await
        .unwrap_err();
    assert_eq!(refused, "The generation was cancelled.");
    let token = own.grant.token.clone();
    let file = own.grant.end().unwrap();
    let call = Call {
        tool: "fetch".into(),
        arguments: json!({ "req": { "url": "/echo" } }),
        context: [(GRANT.to_string(), Value::from(token))]
            .into_iter()
            .collect(),
        ..Call::default()
    };
    let after = support::call_own(&bench.plugins, FETCHER, call).await;
    assert!(
        after.said().contains("has no grant from Uncut"),
        "{}",
        after.said()
    );
    drop(file);
    assert!(!out.with_extension("mp3").exists());
}

#[tokio::test]
async fn a_program_makes_a_file_in_the_project_and_never_has_the_key() {
    let service = Service::new(echo).await;
    let bench = with_program(&service).await;
    let made = bench
        .make(json!({ "generator": "generate.fetcher.tune", "prompt": "a tune" }))
        .await
        .unwrap();
    assert_eq!(fs::read(made.file.path()).unwrap(), SOUND);
    assert_eq!(made.cost, 0.006);
    assert!(
        made.file
            .path()
            .starts_with(bench.project().join("media/generated"))
    );
    assert_eq!(service.last().header("xi-api-key"), Some(KEY));
    drop(made);
    let refusal = bench
        .refusal(json!({ "generator": "generate.fetcher.tune", "prompt": "fail" }))
        .await;
    assert_eq!(refusal, "It didn't work out.");
    let env = Call {
        tool: "env".into(),
        ..Call::default()
    };
    let env = support::call_own(&bench.plugins, FETCHER, env).await;
    assert!(
        !env.said().contains(KEY),
        "the key is in a plugin's variables"
    );
}

#[tokio::test]
async fn a_generator_goes_away_with_its_plugin() {
    let service = Service::new(echo).await;
    let bench = with_program(&service).await;
    let has_tune = async || {
        let listed = bench.generators.list().await;
        listed
            .iter()
            .any(|generator| generator.id == "generate.fetcher.tune")
    };
    assert!(has_tune().await);
    bench.plugins.revoke(FETCHER).await.unwrap();
    assert!(!has_tune().await);
    let refusal = bench
        .make(json!({ "generator": "generate.fetcher.tune", "prompt": "a tune" }))
        .await;
    assert_eq!(
        refusal.err().unwrap().reason,
        GenerateReason::UnknownGenerator
    );
    assert!(service.asked().is_empty());
}

#[tokio::test]
async fn a_key_is_shown_as_set_and_never_itself() {
    let service = Service::new(echo).await;
    let bench = Bench::new(service.addresses()).await;
    let keys = bench.generators.keys();
    let listed = serde_json::to_string(&keys.list().await).unwrap();
    assert!(!listed.contains(KEY));
    for provider in EVERY {
        let debug = format!("{:?}", keys.get(provider).await.unwrap());
        assert!(!debug.contains(KEY), "{debug}");
    }
    for wrong in [
        "",
        "   ",
        "two words",
        "two\nlines",
        "a\u{7}b",
        &"x".repeat(513),
    ] {
        assert!(
            keys.set(KeyProvider::OpenAi, wrong.into()).await.is_err(),
            "{wrong:?}"
        );
    }
    assert!(
        keys.set(KeyProvider::OpenAi, format!("  {KEY}\n"))
            .await
            .is_ok()
    );
    assert_eq!(
        keys.get(KeyProvider::OpenAi)
            .await
            .unwrap()
            .unwrap()
            .reveal(),
        KEY
    );
}
