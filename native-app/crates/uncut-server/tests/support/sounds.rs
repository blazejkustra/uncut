//! A server that plays Openverse and Freesound, and one that misbehaves with files.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use uncut_media::remote::Reach;
use uncut_server::SoundPlaces;
use url::Url;

pub const DEEP: &str = "openverse:eab8a6e2-0ac8-4615-9e0d-ebde30523783";
pub const BOOM: &str = "openverse:b0000000-0000-0000-0000-000000000001";

#[derive(Clone, Debug)]
pub struct Seen {
    pub url: Url,
    pub headers: HashMap<String, String>,
}

impl Seen {
    pub fn path(&self) -> &str {
        self.url.path()
    }

    /// A parameter of the address.
    pub fn parameter(&self, name: &str) -> Option<String> {
        let mut all = self.url.query_pairs();
        all.find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    }
}

/// Writes the whole answer itself, so that it can be a wrong one.
type Answer = dyn Fn(&Seen, &mut TcpStream) + Send + Sync;

pub struct Source {
    pub address: String,
    seen: Arc<Mutex<Vec<Seen>>>,
    answer: Arc<Mutex<Arc<Answer>>>,
}

impl Source {
    pub fn new(answer: impl Fn(&Seen, &mut TcpStream) + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let answer: Arc<Mutex<Arc<Answer>>> = Arc::new(Mutex::new(Arc::new(answer)));
        let (log, answering, here) = (Arc::clone(&seen), Arc::clone(&answer), address.clone());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let (log, answering, here) =
                    (Arc::clone(&log), Arc::clone(&answering), here.clone());
                std::thread::spawn(move || {
                    if let Some(asked) = read(&stream, &here) {
                        log.lock().unwrap().push(asked.clone());
                        let answer = Arc::clone(&answering.lock().unwrap());
                        answer(&asked, &mut stream);
                    }
                });
            }
        });
        Self {
            address,
            seen,
            answer,
        }
    }

    pub fn answer_with(&self, answer: impl Fn(&Seen, &mut TcpStream) + Send + Sync + 'static) {
        *self.answer.lock().unwrap() = Arc::new(answer);
    }

    /// The requests since the last time.
    pub fn take_seen(&self) -> Vec<Seen> {
        std::mem::take(&mut self.seen.lock().unwrap())
    }

    pub fn places(&self) -> SoundPlaces {
        SoundPlaces {
            openverse: self.address.clone(),
            freesound: self.address.clone(),
            reach: Reach::LoopbackAsPublic,
            music: None,
            answer_within: Duration::from_secs(5),
            download_within: Duration::from_secs(10),
        }
    }
}

fn read(stream: &TcpStream, here: &str) -> Option<Seen> {
    let mut lines = BufReader::new(stream).lines().map_while(Result::ok);
    let path = lines.next()?.split(' ').nth(1)?.to_owned();
    let headers = lines.take_while(|line| !line.is_empty());
    let headers = headers.filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        Some((name.to_ascii_lowercase(), value.trim().to_owned()))
    });
    Some(Seen {
        url: Url::parse(here).ok()?.join(&path).ok()?,
        headers: headers.collect(),
    })
}

pub fn say(stream: &mut TcpStream, status: u16, headers: &[(&str, &str)], body: &[u8]) {
    let length = body.len().to_string();
    let mut headers = headers.to_vec();
    if !headers.iter().any(|(name, _)| *name == "content-length") {
        headers.push(("content-length", &length));
    }
    let headers: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let head = format!("HTTP/1.1 {status} -\r\n{headers}connection: close\r\n\r\n");
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body));
}

pub fn say_json(stream: &mut TcpStream, status: u16, body: &Value) {
    let headers = [("content-type", "application/json")];
    say(stream, status, &headers, body.to_string().as_bytes());
}

/// A sound as Openverse lists it, with other fields on top.
pub fn listed(here: &str, other: Value) -> Value {
    let mut sound = json!({
        "id": "eab8a6e2-0ac8-4615-9e0d-ebde30523783",
        "title": "Deep Whoosh #1",
        "foreign_landing_url": "https://freesound.org/people/Kinoton/sounds/351256",
        "url": format!("{here}/files/whoosh.mp3"),
        "creator": "Kinoton",
        "creator_url": "https://freesound.org/people/Kinoton",
        "license": "cc0",
        "license_version": "1.0",
        "license_url": "https://creativecommons.org/publicdomain/zero/1.0/",
        "provider": "freesound",
        "filetype": "mp3",
        "duration": 3155,
        "tags": [{ "name": "whoosh" }, { "name": "swoosh" }],
        "attribution": "",
    });
    let fields = other.as_object().unwrap();
    for (name, value) in fields {
        sound[name] = value.clone();
    }
    sound
}

/// Two sounds that may be offered, and others that may not.
pub fn first_page(here: &str) -> Value {
    let by = json!({
        "id": "b0000000-0000-0000-0000-000000000001",
        "title": "Boom",
        "license": "by",
        "license_version": "4.0",
        "license_url": "https://creativecommons.org/licenses/by/4.0/",
    });
    let with = |id: &str, other: Value| {
        let mut other = other;
        other["id"] = format!("{id}0000000-0000-0000-0000-000000000009").into();
        listed(here, other)
    };
    json!({
        "result_count": 240,
        "page_count": 12,
        "results": [
            listed(here, json!({})),
            listed(here, by),
            with("c", json!({ "license": "by-nc" })),
            with("d", json!({ "license": "sampling+" })),
            with("e", json!({ "url": "http://cdn.example.com/x.mp3" })),
            with("f", json!({ "license": null })),
            with("a", json!({ "license": "" })),
            7,
        ],
    })
}

/// Openverse with one page, sounds by their ids, and a tone behind every file.
pub fn openverse(tone: Vec<u8>) -> impl Fn(&Seen, &mut TcpStream) + Send + Sync {
    move |asked, stream| {
        let here = asked.url.origin().ascii_serialization();
        if asked.path() == "/v1/audio/" {
            return say_json(stream, 200, &first_page(&here));
        }
        if let Some(id) = asked.path().strip_prefix("/v1/audio/") {
            let id = id.trim_end_matches('/');
            return say_json(stream, 200, &listed(&here, json!({ "id": id })));
        }
        say_tone(asked, stream, &tone);
    }
}

pub fn say_tone(asked: &Seen, stream: &mut TcpStream, tone: &[u8]) {
    let range = asked.headers.get("range");
    let range = range.and_then(|range| range.strip_prefix("bytes=")?.split_once('-'));
    let Some((start, end)) = range else {
        return say(stream, 200, &[("content-type", "audio/mpeg")], tone);
    };
    let start: usize = start.parse().unwrap();
    let end = end.parse().unwrap_or(tone.len() - 1);
    let range = format!("bytes {start}-{end}/{}", tone.len());
    let headers = [("content-type", "audio/mpeg"), ("content-range", &range)];
    say(stream, 206, &headers, &tone[start..=end]);
}

/// A second and a half of 440 Hz, made by ffmpeg.
pub fn tone(folder: &std::path::Path, name: &str) -> Vec<u8> {
    let file = folder.join(name);
    let mut ffmpeg = std::process::Command::new("ffmpeg");
    ffmpeg.args(["-v", "error", "-y", "-threads", "2", "-f", "lavfi"]);
    ffmpeg.args(["-i", "sine=frequency=440:duration=1.5"]);
    assert!(ffmpeg.arg(&file).status().unwrap().success());
    std::fs::read(file).unwrap()
}
