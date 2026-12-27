//! Plays Openverse and Freesound with the answers of protocol/sounds.json, so that no search leaves
//! this computer. `load/sound-source.ts` does the same for the TypeScript app.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::thread;

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::Value;

const SAMPLES: u32 = 4000;
const SAMPLES_A_SECOND: u32 = 8000;
/// The address of the source in the answers.
const HERE: &str = "{base}";

#[derive(Deserialize)]
struct List {
    answers: Vec<Answer>,
}

#[derive(Deserialize)]
struct Answer {
    path: String,
    /// What the query has to have in it.
    #[serde(default)]
    with: String,
    status: Option<u16>,
    #[serde(default)]
    headers: HashMap<String, String>,
    json: Option<Value>,
    #[serde(default)]
    tone: bool,
}

/// Serves until the process ends and gives the address.
pub fn start(list: &Path) -> Result<String> {
    let text = fs::read_to_string(list).with_context(|| list.display().to_string())?;
    let List { answers } = serde_json::from_str(&text)?;
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let address = format!("http://{}", listener.local_addr()?);
    let here = address.clone();
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            // A client that goes away in the middle has its own way to say so.
            let _ = serve(stream, &answers, &here);
        }
    });
    Ok(address)
}

fn serve(mut stream: TcpStream, answers: &[Answer], here: &str) -> Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().context("no request")??;
    for line in lines {
        if line?.is_empty() {
            break;
        }
    }
    let target = request.split(' ').nth(1).context("no target")?;
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let answer = answers
        .iter()
        .find(|answer| answer.path == path && query.contains(&answer.with));
    let status = answer.map_or(404, |answer| answer.status.unwrap_or(200));
    let is_tone = answer.is_some_and(|answer| answer.tone);
    let body = match answer.and_then(|answer| answer.json.as_ref()) {
        _ if is_tone => tone(),
        Some(json) => json.to_string().replace(HERE, here).into_bytes(),
        None => Vec::new(),
    };
    let usual_type = if is_tone {
        "audio/wav"
    } else {
        "application/json"
    };
    let mut headers = HashMap::from([
        ("content-type", usual_type.to_owned()),
        ("content-length", body.len().to_string()),
        ("connection", "close".to_owned()),
    ]);
    let own = answer.iter().flat_map(|answer| &answer.headers);
    headers.extend(own.map(|(name, value)| (name.as_str(), value.replace(HERE, here))));
    write!(stream, "HTTP/1.1 {status} x\r\n")?;
    for (name, value) in headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(&body)?;
    Ok(())
}

/// The sound that protocol/sounds.json describes.
pub fn tone() -> Vec<u8> {
    let mut file = b"RIFF".to_vec();
    file.extend((36 + SAMPLES).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes());
    file.extend([1, 0, 1, 0]);
    file.extend(SAMPLES_A_SECOND.to_le_bytes());
    file.extend(SAMPLES_A_SECOND.to_le_bytes());
    file.extend([1, 0, 8, 0]);
    file.extend(b"data");
    file.extend(SAMPLES.to_le_bytes());
    let sample = |at: u32| [200, 56][(at * 880 / SAMPLES_A_SECOND % 2) as usize];
    file.extend((0..SAMPLES).map(sample));
    file
}
