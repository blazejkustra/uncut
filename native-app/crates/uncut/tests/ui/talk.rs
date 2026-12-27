//! A film with speech: whisper-cli is a program of our own that writes the words down, and the
//! speech models come from a server of our own.

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::app::{App, At};
use crate::real::{Place, clips, import};
use crate::studio::agents_of;

/// The source of ffmpeg that sounds while a word is said.
pub fn tone_of(words: &[(String, u32, u32)]) -> String {
    let said = words
        .iter()
        .map(|(_, from, to)| format!("between(t*1000,{from},{to})"));
    let said: Vec<_> = said.collect();
    let quiet = format!("volume=enable='not({})':volume=0", said.join("+"));
    let seconds = words.last().map_or(0, |word| word.2.div_ceil(1000));
    format!("sine=f=300:r=48000:d={seconds},{quiet}")
}

/// Twelve words in eight seconds, with a second of quiet after the seventh.
pub const SAID: [(&str, u32, u32); 12] = [
    ("So", 100, 450),
    ("um", 600, 900),
    ("welcome", 1000, 1350),
    ("to", 1400, 1650),
    ("the", 1700, 1950),
    ("quiet", 2000, 2350),
    ("harbour.", 2400, 2900),
    ("Boats", 4300, 4650),
    ("leave", 4700, 5050),
    ("at", 5100, 5350),
    ("dawn", 5400, 5950),
    ("daily.", 6300, 7100),
];

/// Answers as whisper-cli does, or fails while the file "broken" is there.
const WHISPER: &str = r#"
echo "$*" >> "$here/heard"
if [ -e "$here/broken" ]; then echo "error: failed to read the model" >&2; exit 3; fi
while [ -e "$here/slow" ]; do echo "whisper_print_progress_callback: progress =  40%" >&2; sleep 0.1; done
while [ $# -gt 0 ]; do
  if [ "$1" = "-of" ]; then cp "$here/answer.json" "$2.json"; fi
  shift
done
"#;

pub const MODEL: &str = "large-v3-turbo-q5_0";

pub const WIDE: &str = "1440x900";

pub struct Talk {
    pub place: Place,
    models: String,
    agents: Vec<(String, String)>,
}

pub fn answer(words: &[(String, u32, u32)]) -> Value {
    let token = |(text, from, to): &(String, u32, u32)| {
        json!({
            "text": format!(" {text}"),
            "offsets": { "from": from, "to": to },
            "p": 0.9,
            "t_dtw": u32::midpoint(*from, *to) / 10,
        })
    };
    let parts = words.chunks(12).map(|words| {
        let text: Vec<&str> = words.iter().map(|word| word.0.as_str()).collect();
        json!({
            "offsets": { "from": words[0].1, "to": words[words.len() - 1].2 },
            "text": format!(" {}", text.join(" ")),
            "tokens": words.iter().map(token).collect::<Vec<_>>(),
        })
    });
    json!({ "result": { "language": "en" }, "transcription": parts.collect::<Vec<_>>() })
}

fn said() -> Vec<(String, u32, u32)> {
    let words = SAID.map(|(text, from, to)| (text.to_string(), from, to));
    words.into()
}

impl Talk {
    /// With a speech model that is there already.
    pub fn new() -> Self {
        let talk = Self::without_model("http://127.0.0.1:9");
        let models = talk.place.data().join("models");
        fs::create_dir_all(&models).unwrap();
        fs::write(models.join(format!("ggml-{MODEL}.bin")), "a model").unwrap();
        talk
    }

    pub fn without_model(models: &str) -> Self {
        let place = Place::new();
        let tools = place.path().join("tools");
        fs::create_dir(&tools).unwrap();
        let whisper = tools.join("whisper-cli");
        let lines = format!("#!/bin/sh\nhere={}\n{WHISPER}", tools.display());
        fs::write(&whisper, lines).unwrap();
        fs::set_permissions(&whisper, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(tools.join("answer.json"), answer(&said()).to_string()).unwrap();
        Self {
            place,
            models: models.to_string(),
            agents: Vec::new(),
        }
    }

    pub fn with_agents(mut self, plan: &Value) -> Self {
        self.agents = agents_of(&self.place, plan);
        self
    }

    pub fn tool(&self, name: &str) -> PathBuf {
        self.place.path().join("tools").join(name)
    }

    /// Bars with a tone that sounds while a word is said.
    pub fn clip(&self) -> PathBuf {
        let path = self.place.path().join("talk.mp4");
        let sound = tone_of(&said());
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-threads", "2", "-filter_threads", "2"])
            .args(["-f", "lavfi", "-i", "testsrc2=s=640x360:r=30:d=8"])
            .args(["-f", "lavfi", "-i", &sound])
            .args(["-c:v", "libx264", "-preset", "ultrafast"])
            .args(["-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest"])
            .arg(&path)
            .status();
        assert!(made.unwrap().success());
        path
    }

    pub fn open_at(&self, size: &str) -> App {
        let path = std::env::var("PATH").unwrap_or_default();
        let path = format!("{}:{path}", self.place.path().join("tools").display());
        let (film, data) = (self.place.film(), self.place.data());
        let arguments = [
            film.to_str().unwrap(),
            "--data",
            data.to_str().unwrap(),
            "--size",
            size,
        ];
        let mut variables = vec![
            ("PATH", path.as_str()),
            ("UNCUT_WHISPER_MODEL_URL", &self.models),
        ];
        let agents = self.agents.iter();
        variables.extend(agents.map(|(name, value)| (name.as_str(), value.as_str())));
        App::start_with(&arguments, &variables)
    }

    /// The film with the talk on its main track, and its words to read.
    pub fn open(&self) -> App {
        let clip = self.clip();
        let mut app = self.open_at(WIDE);
        import(&mut app, &[&clip]);
        app.press("Add talk.mp4 to the end of the main track");
        app.until("on the timeline", |app| clips(app, "V1").len() == 1);
        app.press("Transcript");
        app
    }

    pub fn read(&self) -> App {
        let mut app = self.open();
        app.press("Transcribe talk.mp4");
        app.until("the words", |app| count(app) == 12);
        app.until("the pauses", |app| {
            !app.state()["words"]["pauses"].is_null()
        });
        app
    }
}

pub fn count(app: &mut App) -> u64 {
    app.state()["words"]["count"].as_u64().unwrap_or(0)
}

pub fn text(app: &mut App) -> String {
    let state = app.state();
    state["words"]["text"].as_str().unwrap_or("").to_string()
}

/// The middle of a word of the transcript.
pub fn word(app: &mut App, index: usize) -> At {
    let state = app.state();
    let place = &state["words"]["places"][index];
    At(place[0].as_f64().unwrap(), place[1].as_f64().unwrap())
}

pub fn revision(app: &mut App) -> f64 {
    app.number_in("/project/revision")
}

/// Sends every model as twenty bytes, the last half only when `is_whole`. A second request goes on
/// where the first one ended.
pub fn model_server(is_whole: bool) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let turn = counted.fetch_add(1, Ordering::SeqCst);
            std::thread::spawn(move || send_model(stream, is_whole || turn > 0));
        }
    });
    (address, asked)
}

fn send_model(mut stream: TcpStream, is_whole: bool) {
    let lines = BufReader::new(stream.try_clone().unwrap()).lines();
    let lines: Vec<String> = lines
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let range = lines.iter().find_map(|line| {
        let line = line.to_ascii_lowercase();
        let from = line.strip_prefix("range: bytes=")?.trim_end_matches('-');
        from.parse::<usize>().ok()
    });
    let from = range.unwrap_or(0);
    let status = match range {
        Some(_) => format!("206 Partial Content\r\nContent-Range: bytes {from}-19/20"),
        None => "200 OK".to_string(),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        20 - from
    );
    let body = &b"twenty bytes of model"[from..20];
    let half = body.len() / 2;
    let sent = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&body[..half]));
    if sent.is_err() {
        return;
    }
    if !is_whole {
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    stream.write_all(&body[half..]).ok();
}
