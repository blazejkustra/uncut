//! The services behind the built-in generators, played by a server on this computer: what is sent,
//! where the key goes, and what a refusal says.

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use support::bench::{Bench, EVERY, KEY};
use support::service::{Asked, Service, answer, json_answer, redirect};
use uncut_plugins::generators::{Addresses, GenerateReason};
use uncut_protocol::KeyProvider;

const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\npicture";
const SOUND: &[u8] = b"ID3sound";
const VIDEO: &[u8] = b"\0\0\0\x18ftypmp42video";
fn picture() -> Value {
    json!({ "generator": "generate.gpt-image", "prompt": "a fox" })
}

fn sound() -> Value {
    json!({ "generator": "generate.sound", "prompt": "a door", "seconds": 2 })
}

fn video() -> Value {
    json!({ "generator": "generate.veo", "prompt": "a drone shot", "size": "9:16", "seconds": 6 })
}

const OPERATION: &str = "models/veo-3.1-generate-preview/operations/op1";

fn done(video: &str) -> Value {
    json!({ "name": OPERATION, "done": true, "response": {
        "generateVideoResponse": { "generatedSamples": [{ "video": { "uri": video } }] },
    }})
}

fn is_start(asked: &Asked) -> bool {
    asked.path.ends_with(":predictLongRunning")
}

fn is_look(asked: &Asked) -> bool {
    asked.path == format!("/v1beta/{OPERATION}")
}

#[tokio::test]
async fn a_picture_is_asked_for_as_openai_documents_it() {
    let service = Service::new(|_| {
        json_answer(
            200,
            &json!({
                "data": [{ "b64_json": STANDARD.encode(PICTURE) }],
                "usage": { "input_tokens": 20, "output_tokens": 1584 },
            }),
        )
    })
    .await;
    let bench = Bench::new(service.addresses()).await;
    let made = bench.make(picture()).await.unwrap();
    assert_eq!(std::fs::read(made.file.path()).unwrap(), PICTURE);
    assert_eq!((made.model.as_str(), made.cost), ("gpt-image-2", 0.048));
    let asked = service.last();
    assert_eq!(
        (asked.method.as_str(), asked.path.as_str()),
        ("POST", "/v1/images/generations")
    );
    assert_eq!(
        asked.header("authorization"),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_eq!(
        asked.json(),
        json!({
            "model": "gpt-image-2", "prompt": "a fox", "size": "1536x1024", "quality": "medium", "n": 1,
        })
    );
    assert_eq!(bench.sent.load(Ordering::Relaxed), 1);
    let path = made.file.keep();
    assert_eq!(
        path.parent().unwrap(),
        bench.project().join("media/generated")
    );
    assert_eq!(bench.files().len(), 1);
}

#[tokio::test]
async fn a_sound_is_asked_for_as_elevenlabs_documents_it() {
    let service = Service::new(|_| answer(200, "audio/mpeg", SOUND)).await;
    let bench = Bench::new(service.addresses()).await;
    let made = bench.make(sound()).await.unwrap();
    assert_eq!(std::fs::read(made.file.path()).unwrap(), SOUND);
    assert_eq!(
        (made.model.as_str(), made.cost),
        ("eleven_text_to_sound_v2", 0.02)
    );
    let asked = service.last();
    assert_eq!(
        asked.path,
        "/v1/sound-generation?output_format=mp3_44100_128"
    );
    assert_eq!(asked.header("xi-api-key"), Some(KEY));
    assert_eq!(
        asked.body,
        r#"{"text":"a door","duration_seconds":2,"model_id":"eleven_text_to_sound_v2"}"#
    );
    drop(made);
    assert_eq!(bench.files(), Vec::<String>::new(), "a file nobody kept");
}

#[tokio::test]
async fn a_video_is_started_waited_for_and_fetched() {
    let looks = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&looks);
    let service = Service::new(|_| answer(500, "text/plain", "")).await;
    let file = format!("{}/v1beta/files/abc:download?alt=media", service.address);
    service.answers(move |asked| {
        if is_start(asked) {
            return json_answer(200, &json!({ "name": OPERATION }));
        }
        if is_look(asked) {
            let is_done = counted.fetch_add(1, Ordering::Relaxed) > 0;
            let waiting = json!({ "name": OPERATION });
            return json_answer(200, &if is_done { done(&file) } else { waiting });
        }
        answer(200, "video/mp4", VIDEO)
    });
    let bench = Bench::new(service.addresses()).await;
    let made = bench.make(video()).await.unwrap();
    assert_eq!(std::fs::read(made.file.path()).unwrap(), VIDEO);
    assert_eq!(
        (made.model.as_str(), made.cost),
        ("veo-3.1-generate-preview", 2.4)
    );
    let asked = service.asked();
    assert_eq!(
        asked[0].path,
        "/v1beta/models/veo-3.1-generate-preview:predictLongRunning"
    );
    assert_eq!(
        asked[0].json(),
        json!({
            "instances": [{ "prompt": "a drone shot" }],
            "parameters": { "aspectRatio": "9:16", "durationSeconds": 6, "resolution": "720p" },
        })
    );
    assert_eq!(looks.load(Ordering::Relaxed), 2);
    assert!(
        asked
            .iter()
            .all(|asked| asked.header("x-goog-api-key") == Some(KEY))
    );
    assert_eq!(
        bench.sent.load(Ordering::Relaxed),
        1,
        "looking costs nothing"
    );
    let said = bench.said.lock().unwrap().join("|");
    assert!(
        said.starts_with("Asking Veo…|Veo is making the video… 0 s|"),
        "{said}"
    );
    assert!(said.ends_with("|Downloading the video…"), "{said}");
}

#[tokio::test]
async fn a_refusal_is_a_sentence_without_the_key() {
    let service = Service::new(|_| answer(500, "text/plain", "")).await;
    let bench = Bench::new(service.addresses()).await;
    let cases = [
        (
            401,
            json!({ "error": { "message": format!("Incorrect API key: {KEY}.") } }),
            "OpenAI didn't accept your key: Incorrect API key: [key].. Check it in Settings › Keys.",
        ),
        (
            429,
            json!({ "error": { "message": "You exceeded your current quota" } }),
            "OpenAI says too many requests or no credit left: You exceeded your current quota.",
        ),
        (
            500,
            json!({ "error": "boom" }),
            "OpenAI refused the request: boom.",
        ),
        (
            200,
            json!({ "data": [] }),
            "OpenAI's reply has no picture in it.",
        ),
    ];
    for (status, body, words) in cases {
        service.answers(move |_| json_answer(status, &body));
        assert_eq!(bench.refusal(picture()).await, words);
    }
    service.answers(|_| answer(200, "text/html", "<html>"));
    assert_eq!(
        bench.refusal(picture()).await,
        "OpenAI answered with something that isn't JSON."
    );
    service.answers(|_| json_answer(200, &json!({ "ok": true })));
    assert_eq!(
        bench.refusal(sound()).await,
        "ElevenLabs answered with text instead of a sound."
    );
    service.answers(|_| {
        json_answer(
            422,
            &json!({ "detail": [{ "msg": "too short" }, { "msg": "no" }] }),
        )
    });
    assert_eq!(
        bench.refusal(sound()).await,
        "ElevenLabs refused the request: too short; no."
    );
    service.answers(|asked| {
        if is_start(asked) {
            return json_answer(200, &json!({ "name": OPERATION }));
        }
        json_answer(
            200,
            &json!({ "done": true, "error": { "message": format!("blocked {KEY}") } }),
        )
    });
    assert_eq!(
        bench.refusal(video()).await,
        "Veo couldn't make it: blocked [key]"
    );
}

#[tokio::test]
async fn an_operation_name_leads_nowhere_else() {
    let service =
        Service::new(|_| json_answer(200, &json!({ "name": "https://evil.example/x?y" }))).await;
    let bench = Bench::new(service.addresses()).await;
    assert_eq!(
        bench.refusal(video()).await,
        "Google's reply has no operation to wait for."
    );
    assert_eq!(service.asked().len(), 1);
}

#[tokio::test]
async fn a_service_that_is_down_says_so() {
    let gone = Service::new(|_| answer(200, "text/plain", ""))
        .await
        .addresses();
    let bench = Bench::new(gone).await;
    let refusal = bench.refusal(picture()).await;
    assert!(refusal.starts_with("Couldn't reach OpenAI: "), "{refusal}");
}

/// A video that lies on another server, which the first may not tell the key.
async fn with_download_at(first: &Service, address: String) {
    first.answers(move |asked| match () {
        () if is_start(asked) => json_answer(200, &json!({ "name": OPERATION })),
        () if is_look(asked) => json_answer(200, &done(&address)),
        () => answer(200, "video/mp4", VIDEO),
    });
}

#[tokio::test]
async fn the_key_stays_with_its_service_when_a_download_moves_on() {
    let google = Service::new(|_| answer(500, "text/plain", "")).await;
    let elsewhere = Service::new(|_| answer(200, "video/mp4", VIDEO)).await;
    let bench = Bench::new(google.addresses()).await;

    with_download_at(&google, format!("{}/bucket/a.mp4", elsewhere.address)).await;
    bench.make(video()).await.unwrap();
    assert!(!elsewhere.last().has(KEY), "the key went to another server");

    let file = format!("{}/files/a:download", google.address);
    with_download_at(&google, format!("{}/moved", elsewhere.address)).await;
    let back = file.clone();
    elsewhere.answers(move |_| redirect(&back));
    bench.make(video()).await.unwrap();
    assert!(!elsewhere.last().has(KEY));
    assert_eq!(google.last().path, "/files/a:download");
    assert_eq!(
        google.last().header("x-goog-api-key"),
        Some(KEY),
        "back at the service"
    );
}

#[tokio::test]
async fn a_request_with_the_key_follows_no_redirect() {
    let elsewhere = Service::new(|_| answer(200, "audio/mpeg", SOUND)).await;
    let to = format!("{}/v1/sound-generation", elsewhere.address);
    let service = Service::new(move |_| redirect(&to)).await;
    let bench = Bench::new(service.addresses()).await;
    let refusal = bench.refusal(sound()).await;
    assert_eq!(refusal, "ElevenLabs refused it.");
    assert!(elsewhere.asked().is_empty());
}

#[tokio::test]
async fn a_download_has_a_public_address_and_ends_somewhere() {
    let google = Service::new(|_| answer(500, "text/plain", "")).await;
    let round = format!("{}/round", google.address);
    let bench = Bench::new(google.addresses()).await;
    let start = round.clone();
    google.answers(move |asked| match () {
        () if is_start(asked) => json_answer(200, &json!({ "name": OPERATION })),
        () if is_look(asked) => json_answer(200, &done(&start)),
        () => redirect(&round),
    });
    let refusal = bench.refusal(video()).await;
    assert_eq!(refusal, "Google's download redirected more than 5 times.");
    for (address, reason) in [
        ("file:///etc/passwd", "the file's address isn't https"),
        ("ftp://127.0.0.1/a", "the file's address isn't https"),
        (
            "http://192.168.1.1/a",
            "192.168.1.1 is a private or local address",
        ),
        (
            "http://[::ffff:10.0.0.1]/a",
            "[::ffff:a00:1] is a private or local address",
        ),
    ] {
        with_download_at(&google, address.into()).await;
        let refusal = bench.refusal(video()).await;
        assert_eq!(
            refusal,
            format!("Google's download can't be fetched: {reason}.")
        );
    }
}

#[tokio::test]
async fn an_address_without_https_gets_no_key() {
    let service = Service::new(|_| answer(200, "audio/mpeg", SOUND)).await;
    let addresses = Addresses {
        reach: uncut_media::remote::Reach::Public,
        ..service.addresses()
    };
    let bench = Bench::new(addresses).await;
    let refusal = bench.refusal(sound()).await;
    assert_eq!(
        refusal,
        "ElevenLabs: the file's address isn't https, so your key wasn't sent."
    );
    assert!(service.asked().is_empty());
}

#[tokio::test]
async fn a_broken_or_empty_download_leaves_no_file() {
    let service = Service::new(|_| answer(200, "audio/mpeg", "")).await;
    let bench = Bench::new(service.addresses()).await;
    assert_eq!(
        bench.refusal(sound()).await,
        "ElevenLabs sent an empty file."
    );
    service.answers(|_| {
        let mut broken = answer(200, "audio/mpeg", "ID3");
        broken
            .headers_mut()
            .insert("content-length", "9000".parse().unwrap());
        broken
    });
    let refusal = bench.refusal(sound()).await;
    let is_told = refusal.contains("broke off") || refusal.starts_with("Couldn't reach");
    assert!(is_told, "{refusal}");
}

#[tokio::test]
async fn a_cancelled_job_stops_at_once_and_leaves_no_file() {
    let service = Service::new(|_| json_answer(200, &json!({ "name": OPERATION }))).await;
    let bench = Bench::new(service.addresses()).await;
    let cancel = bench.cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        cancel.cancel();
    });
    let refusal = tokio::time::timeout(Duration::from_secs(5), bench.refusal(video())).await;
    assert_eq!(refusal.unwrap(), "Cancelled.");
    let asked = service.asked().len();
    tokio::time::sleep(Duration::from_millis(100)).await;
    // One question may have been on its way.
    assert!(service.asked().len() <= asked + 1, "it went on asking");
}

#[tokio::test]
async fn nothing_is_sent_without_a_key_or_with_a_wrong_request() {
    let service = Service::new(|_| answer(200, "audio/mpeg", SOUND)).await;
    let bench = Bench::new(service.addresses()).await;
    let keys = bench.generators.keys();
    keys.remove(KeyProvider::OpenAi).await.unwrap();
    let refusal = bench.make(picture()).await.err().unwrap();
    assert_eq!(refusal.reason, GenerateReason::NeedsKey);
    assert_eq!(
        refusal.message,
        "Needs your OpenAI key. Add it in Settings › Keys."
    );
    for (asked, words) in [
        (
            json!({ "generator": "generate.gpt-image", "prompt": "x", "size": "2x2" }),
            "size must be one of 1536x1024, 1024x1024, 1024x1536.",
        ),
        (
            json!({ "generator": "generate.veo", "prompt": "x", "seconds": 5 }),
            "seconds must be 4, 6, 8.",
        ),
        (
            json!({ "generator": "generate.veo", "prompt": "x", "size": "1:1" }),
            "size must be 16:9 or 9:16 (an aspect ratio).",
        ),
        (
            json!({ "generator": "generate.sound", "prompt": "x", "seconds": 31 }),
            "seconds must be from 0.5 to 30.",
        ),
        (
            json!({ "generator": "generate.sound", "prompt": "  " }),
            "Write a prompt first: what should it make?",
        ),
        (
            json!({ "generator": "generate.gpt-image", "prompt": "x", "options": { "a": "b" } }),
            "options are only for a plugin's generators; generate.gpt-image takes size and seconds.",
        ),
    ] {
        assert_eq!(bench.make(asked).await.err().unwrap().message, words);
    }
    assert!(service.asked().is_empty());
}

#[tokio::test]
async fn estimates_come_from_the_published_prices() {
    let bench = Bench::new(Addresses::default()).await;
    let cases = [
        (picture(), 0.048),
        (
            json!({ "generator": "generate.gpt-image", "prompt": "a fox", "size": "1024x1024" }),
            0.032,
        ),
        (
            json!({ "generator": "generate.sound", "prompt": "x" }),
            0.05,
        ),
        (json!({ "generator": "generate.veo", "prompt": "x" }), 1.6),
        (json!({ "generator": "generate.svg", "prompt": "x" }), 0.0),
    ];
    for (asked, estimate) in cases {
        let planned = bench
            .generators
            .plan(asked.as_object().unwrap())
            .await
            .unwrap();
        assert_eq!(planned.plan.estimate, estimate, "{asked}");
    }
}

#[tokio::test]
async fn an_address_in_the_internet_only_is_the_default() {
    let addresses = Addresses::default();
    assert_eq!(addresses.reach, uncut_media::remote::Reach::Public);
    for provider in EVERY {
        let service = addresses.service(provider).unwrap();
        assert_eq!(service.base.scheme(), "https");
    }
}
