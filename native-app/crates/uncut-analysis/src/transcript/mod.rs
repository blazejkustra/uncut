//! Speech to words on this computer, with whisper.cpp.

mod answer;
mod guard;
mod names;
mod phrases;
mod placing;
mod retakes;
mod speech;
mod whisper;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::time::{Duration, SystemTime};

use rustix::process::{Pid, test_kill_process};
use serde_json::{Map, Value};
use uncut_compat::trouble;
use uncut_media::tools::{Reins, follow};

pub use self::guard::Doubt;
use self::guard::believed;
pub(crate) use self::names::names_of_brief;
use self::names::{correct_text, correct_words};
use self::phrases::{PHRASES_FROM, Span, phrases_in};
use self::placing::place;
pub use self::retakes::retakes_of;
pub use self::speech::{Heard, Segment, Word};
use self::speech::{segment_value, words_value};
use self::whisper::Sound;
pub use self::whisper::{NO_WHISPER, WHISPER_PROGRAM, Whisper};
use crate::job::{AnalysisError, Job, time_limit};
use crate::loudness::{LEVEL_RATE, Levels, milliseconds, to_millisecond, without_sound};
use crate::messages::{duration_in, is_no_stream, out_time_in, unreadable};

/// `auto` lets the model find out which language it is.
pub const ANY_LANGUAGE: &str = "auto";

const LEAST_LIMIT: Duration = Duration::from_secs(60 * 60);
const SAMPLE_RATE: usize = 16_000;
const SAMPLE_BYTES: usize = 2;
/// The share of the work it takes to read the sound.
const READING: f64 = 0.05;
const HEARING: f64 = 0.94;

const FOLDER_NAME: &str = "uncut-transcript-";
/// A folder that doesn't say whose it is goes when it's this old.
const FORGOTTEN: Duration = Duration::from_secs(60 * 60);

/// How a transcript is made.
#[derive(Clone, Debug)]
pub struct Listening {
    pub whisper: Whisper,
    /// `auto`, or a code such as `en`.
    pub language: String,
    /// What the speech is likely to name.
    pub names: Vec<String>,
}

struct Phrase {
    span: Span,
    text: String,
    words: (usize, usize),
    doubt: Option<Doubt>,
}

#[derive(Default)]
struct Transcript {
    heard: Heard,
    /// None for a short recording, which is heard whole.
    phrases: Option<Vec<Phrase>>,
    /// Whether the words were put where the sound has them.
    are_placed: bool,
}

/// 16 kHz mono sound of 16 bit samples.
struct Recording {
    samples: Vec<u8>,
    seconds: Option<f64>,
}

/// The words of the first sound of a file.
pub fn transcribe(
    path: &Path,
    listening: &Listening,
    job: &mut Job,
) -> Result<Value, AnalysisError> {
    let reins = job.reins(time_limit(LEAST_LIMIT, job.seconds));
    let Some(recording) = record(path, &reins, job)? else {
        return Ok(without_sound());
    };
    let folder = tempfile::Builder::new()
        .prefix(&format!("{FOLDER_NAME}{}-", process::id()))
        .rand_bytes(6)
        .tempdir()
        .map_err(unwritable)?;
    let mut on_progress = |done: f64| (job.on_progress)((READING + HEARING * done).min(0.99));
    let ear = Ear {
        listening,
        reins: &reins,
        folder: folder.path(),
    };
    let mut transcript = if recording
        .seconds
        .is_some_and(|length| length > PHRASES_FROM)
    {
        ear.hear_phrases(&recording, &mut on_progress)?
    } else {
        ear.hear_whole(&recording, &mut on_progress)?
    };
    transcript.place(&recording.samples);
    transcript.correct(&listening.names);
    Ok(transcript.into_value(listening, recording.seconds))
}

/// Reads the sound. None for a file without any.
fn record(path: &Path, reins: &Reins, job: &mut Job) -> Result<Option<Recording>, AnalysisError> {
    let mut command = job.tools.ffmpeg_measuring(path, &[])?;
    let rate = SAMPLE_RATE.to_string();
    command.args([
        "-map", "0:a:0", "-vn", "-sn", "-dn", "-ac", "1", "-ar", &rate,
    ]);
    command.args(["-f", "s16le", "-acodec", "pcm_s16le", "pipe:1"]);
    let mut samples = Vec::new();
    let mut length = None;
    let mut decoded = 0.0;
    let known = job.seconds;
    let ended = follow(
        command,
        reins,
        &mut |bytes| samples.extend_from_slice(bytes),
        &mut |line| {
            length = length.or_else(|| duration_in(line));
            if let Some(seconds) = out_time_in(line) {
                decoded = seconds;
                if let Some(length) = known.or(length).filter(|length| *length > 0.0) {
                    (job.on_progress)(READING * (seconds / length).min(1.0));
                }
            }
        },
    )?;
    if ended.code != 0 {
        return if is_no_stream(&ended.messages) {
            Ok(None)
        } else {
            let why = unreadable("sound", ended.code, &ended.messages);
            Err(AnalysisError::Failed(why))
        };
    }
    let seconds = if decoded > 0.0 {
        Some(decoded)
    } else {
        known.or(length)
    };
    Ok(Some(Recording { samples, seconds }))
}

fn unwritable(error: std::io::Error) -> AnalysisError {
    AnalysisError::failed(format!(
        "Uncut couldn't save the sound for the speech model: {}.",
        trouble::reason(&error)
    ))
}

impl Recording {
    fn levels(&self) -> Vec<f32> {
        let mut levels = Levels::new(SAMPLE_RATE / LEVEL_RATE);
        levels.add(&self.samples);
        levels.finish()
    }

    fn part(&self, span: Span) -> &[u8] {
        let first = (span.start * SAMPLE_RATE as f64).floor() as usize * SAMPLE_BYTES;
        let end = (span.end * SAMPLE_RATE as f64).ceil() as usize * SAMPLE_BYTES;
        let end = end.min(self.samples.len());
        &self.samples[first.min(end)..end]
    }
}

/// A WAV file of 16 bit mono samples.
fn wav(samples: &[u8]) -> Vec<u8> {
    let four = |value: usize| u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes();
    let two = |value: u16| value.to_le_bytes();
    let mut file = Vec::with_capacity(44 + samples.len());
    file.extend_from_slice(b"RIFF");
    file.extend_from_slice(&four(36 + samples.len()));
    file.extend_from_slice(b"WAVEfmt ");
    file.extend_from_slice(&four(16));
    file.extend_from_slice(&two(1));
    file.extend_from_slice(&two(1));
    file.extend_from_slice(&four(SAMPLE_RATE));
    file.extend_from_slice(&four(SAMPLE_RATE * SAMPLE_BYTES));
    file.extend_from_slice(&two(2));
    file.extend_from_slice(&two(16));
    file.extend_from_slice(b"data");
    file.extend_from_slice(&four(samples.len()));
    file.extend_from_slice(samples);
    file
}

struct Ear<'a> {
    listening: &'a Listening,
    reins: &'a Reins,
    folder: &'a Path,
}

impl Ear<'_> {
    fn write(&self, name: &str, samples: &[u8]) -> Result<PathBuf, AnalysisError> {
        let path = self.folder.join(name);
        fs::write(&path, wav(samples)).map_err(unwritable)?;
        Ok(path)
    }

    fn hear(
        &self,
        sounds: &[Sound],
        language: &str,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Vec<Heard>, AnalysisError> {
        let whisper = &self.listening.whisper;
        whisper.hear(sounds, language, self.reins, on_progress)
    }

    fn hear_whole(
        &self,
        recording: &Recording,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Transcript, AnalysisError> {
        let sound = Sound {
            path: self.write("audio.wav", &recording.samples)?,
            seconds: recording.seconds,
        };
        let mut heard = self.hear(&[sound], &self.listening.language, on_progress)?;
        Ok(Transcript {
            heard: heard.pop().unwrap_or_default(),
            phrases: None,
            are_placed: false,
        })
    }

    fn hear_phrases(
        &self,
        recording: &Recording,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<Transcript, AnalysisError> {
        let spans = phrases_in(&recording.levels());
        let mut sounds = Vec::with_capacity(spans.len());
        for (index, span) in spans.iter().enumerate() {
            let name = format!("phrase-{index:04}.wav");
            sounds.push(Sound {
                path: self.write(&name, recording.part(*span))?,
                seconds: None,
            });
        }
        let mut answers = if sounds.is_empty() {
            Vec::new()
        } else {
            self.hear(&sounds, &self.listening.language, on_progress)?
        };
        let asked = &self.listening.language;
        let language = if asked == ANY_LANGUAGE {
            let language = main_language(&spans, &answers);
            if let Some(language) = &language {
                self.hear_strays_again(language, sounds, &mut answers)?;
            }
            language
        } else {
            Some(asked.clone())
        };
        let mut transcript = merged(&spans, answers);
        transcript.heard.language = language;
        Ok(transcript)
    }

    /// A phrase in another language than the rest was misheard.
    fn hear_strays_again(
        &self,
        language: &str,
        sounds: Vec<Sound>,
        answers: &mut [Heard],
    ) -> Result<(), AnalysisError> {
        let is_stray = |heard: &Heard| {
            let other = heard.language.as_deref();
            other.is_some_and(|other| other != language)
        };
        let (places, sounds): (Vec<usize>, Vec<Sound>) = sounds
            .into_iter()
            .enumerate()
            .filter(|(index, _)| is_stray(&answers[*index]))
            .unzip();
        if sounds.is_empty() {
            return Ok(());
        }
        let again = self.hear(&sounds, language, &mut |_| {})?;
        for (place, heard) in places.into_iter().zip(again) {
            answers[place] = heard;
        }
        Ok(())
    }
}

/// The language most of the speech is in.
fn main_language(spans: &[Span], answers: &[Heard]) -> Option<String> {
    let mut lengths: Vec<(&str, f64)> = Vec::new();
    for (span, heard) in spans.iter().zip(answers) {
        let Some(language) = heard.language.as_deref() else {
            continue;
        };
        match lengths.iter_mut().find(|(known, _)| *known == language) {
            Some((_, length)) => *length += span.length(),
            None => lengths.push((language, span.length())),
        }
    }
    lengths.sort_by(|a, b| b.1.total_cmp(&a.1));
    lengths.first().map(|(language, _)| (*language).to_owned())
}

/// The answers as one, in seconds of the recording. A phrase without words is left out.
fn merged(spans: &[Span], answers: Vec<Heard>) -> Transcript {
    let mut all = Heard::default();
    let mut phrases = Vec::new();
    let mut last_start = 0.0;
    for (span, heard) in spans.iter().zip(answers) {
        let (heard, doubt) = believed(heard, to_millisecond(span.length()));
        if heard.words.is_empty() {
            continue;
        }
        let first = all.words.len();
        let at = |seconds: f64| to_millisecond((span.start + seconds).min(span.end));
        for word in heard.words {
            last_start = at(word.start).max(last_start);
            all.words.push(Word {
                start: last_start,
                end: at(word.end).max(last_start),
                moments: word.moments.map(|(first, last)| (at(first), at(last))),
                ..word
            });
        }
        let lines = heard.segments.iter().map(|line| line.text.trim());
        phrases.push(Phrase {
            span: *span,
            text: lines.collect::<Vec<_>>().join(" "),
            words: (first, all.words.len()),
            doubt,
        });
        all.segments
            .extend(heard.segments.into_iter().map(|segment| Segment {
                start: at(segment.start),
                end: at(segment.end),
                words: (segment.words.0 + first, segment.words.1 + first),
                ..segment
            }));
    }
    Transcript {
        heard: all,
        phrases: Some(phrases),
        are_placed: false,
    }
}

impl Transcript {
    /// Puts the words, and the edges of the lines, where the sound has them.
    fn place(&mut self, samples: &[u8]) {
        self.are_placed = place(&mut self.heard.words, samples);
        if !self.are_placed {
            return;
        }
        for segment in &mut self.heard.segments {
            let words = &self.heard.words[segment.words.0..segment.words.1];
            if let (Some(first), Some(last)) = (words.first(), words.last()) {
                (segment.start, segment.end) = (first.start, last.end);
            }
        }
    }

    fn correct(&mut self, names: &[String]) {
        let corrections = correct_words(&mut self.heard.words, names);
        for segment in &mut self.heard.segments {
            correct_text(&mut segment.text, &corrections);
        }
        for phrase in self.phrases.iter_mut().flatten() {
            correct_text(&mut phrase.text, &corrections);
        }
    }

    fn into_value(self, listening: &Listening, seconds: Option<f64>) -> Value {
        let asked = &listening.language;
        let given = Some(asked.clone()).filter(|asked| asked != ANY_LANGUAGE);
        let mut value = Map::new();
        let mut insert = |key: &str, field: Value| value.insert(key.to_owned(), field);
        insert("hasAudio", true.into());
        if let Some(seconds) = seconds {
            insert("seconds", milliseconds(seconds));
        }
        if let Some(language) = self.heard.language.or(given) {
            insert("language", language.into());
        }
        insert("requestedLanguage", asked.clone().into());
        insert("model", listening.whisper.model_id.clone().into());
        let segments = self.heard.segments.iter().map(segment_value);
        insert("segments", segments.collect());
        insert("placed", self.are_placed.into());
        insert("words", words_value(&self.heard.words, self.are_placed));
        if let Some(phrases) = self.phrases {
            insert("phrases", phrases.into_iter().map(phrase_value).collect());
        }
        value.into()
    }
}

fn phrase_value(phrase: Phrase) -> Value {
    let mut value = segment_value(&Segment {
        start: phrase.span.start,
        end: phrase.span.end,
        text: phrase.text,
        words: phrase.words,
    });
    if let Some(doubt) = phrase.doubt {
        value.insert("dropped".to_owned(), doubt.name().into());
    }
    value.into()
}

/// Whether the words of a cached transcript have the times an older Uncut gave them, which can be
/// half a second off. Reading the sound again places them.
pub fn has_old_times(result: &Value) -> bool {
    result["hasAudio"] == true && result.get("placed").is_none()
}

/// Whether a cached value is what this analysis finds. A long recording that was heard whole, by an
/// older Uncut, isn't.
pub(crate) fn is_transcript(result: &Value) -> bool {
    match result["hasAudio"].as_bool() {
        None => return false,
        Some(false) => return true,
        Some(true) => {}
    }
    let seconds = result.get("seconds");
    let phrases = result.get("phrases");
    let is_long = seconds
        .and_then(Value::as_f64)
        .is_some_and(|seconds| seconds > PHRASES_FROM);
    let (Some(words), Some(segments)) = (result["words"].as_array(), result["segments"].as_array())
    else {
        return false;
    };
    let is_word = |word: &Value| {
        let numbers = ["start", "end", "p"];
        word["text"].is_string() && numbers.iter().all(|key| word[key].is_number())
    };
    let are_spans = |list: &[Value]| list.iter().all(|span| is_span(span, words.len()));
    !(is_long && phrases.is_none())
        && seconds.is_none_or(Value::is_number)
        && result.get("language").is_none_or(Value::is_string)
        && words.iter().all(is_word)
        && are_spans(segments)
        && phrases.is_none_or(|phrases| phrases.as_array().is_some_and(|list| are_spans(list)))
}

fn is_span(span: &Value, words: usize) -> bool {
    let range: Option<Vec<u64>> = span["words"]
        .as_array()
        .and_then(|range| range.iter().map(Value::as_u64).collect());
    let is_range = matches!(range.as_deref(), Some([first, end])
        if first <= end && usize::try_from(*end).is_ok_and(|end| end <= words));
    span["text"].is_string() && span["start"].is_number() && span["end"].is_number() && is_range
}

/// Removes the folders that an Uncut which was forced to quit left behind.
pub fn sweep_forgotten_folders(parent: &Path) {
    let entries = fs::read_dir(parent).into_iter().flatten().flatten();
    for entry in entries {
        let name = entry.file_name();
        let Some(rest) = name
            .to_str()
            .and_then(|name| name.strip_prefix(FOLDER_NAME))
        else {
            continue;
        };
        let modified = entry.metadata().and_then(|metadata| metadata.modified());
        if is_forgotten(rest, modified.ok()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// `rest`: the process that made the folder, unless an old Uncut did, and six random letters.
fn is_forgotten(rest: &str, modified: Option<SystemTime>) -> bool {
    let (owner, random) = match rest.split_once('-') {
        Some((owner, random)) => (Some(owner), random),
        None => (None, rest),
    };
    if random.len() != 6 || !random.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return false;
    }
    match owner.map(str::parse::<i32>) {
        Some(Ok(owner)) => Pid::from_raw(owner).is_some_and(|owner| !is_alive(owner)),
        Some(Err(_)) => false,
        None => {
            let age = modified.and_then(|time| time.elapsed().ok());
            age.is_some_and(|age| age > FORGOTTEN)
        }
    }
}

fn is_alive(process: Pid) -> bool {
    !matches!(test_kill_process(process), Err(rustix::io::Errno::SRCH))
}

/// The phrases of a cached transcript that are said again later, with the phrase where they're said
/// the last time.
pub fn retakes_in(transcript: &Value) -> BTreeMap<usize, usize> {
    let list = |key: &str| transcript[key].as_array().into_iter().flatten();
    let words: Vec<&str> = list("words")
        .map(|word| word["text"].as_str().unwrap_or_default())
        .collect();
    let phrases: Vec<(usize, usize)> = list("phrases")
        .map(|phrase| {
            let at = |place: usize| phrase["words"][place].as_u64().unwrap_or_default() as usize;
            (at(0), at(1))
        })
        .collect();
    retakes_of(&phrases, &words)
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_core::transcript::Quiet;

    use super::*;

    fn word(text: &str, start: f64) -> Word {
        Word {
            text: text.to_owned(),
            start,
            end: start + 0.4,
            sureness: 0.9,
            moments: None,
            quiet: Quiet::default(),
        }
    }

    fn line(language: &str, texts: &[&str]) -> Heard {
        let words = texts.iter().enumerate();
        Heard {
            language: Some(language.to_owned()),
            words: words.map(|(i, text)| word(text, i as f64 / 2.0)).collect(),
            segments: vec![Segment {
                start: 0.0,
                end: 9.0,
                text: texts.join(" "),
                words: (0, texts.len()),
            }],
        }
    }

    #[test]
    fn phrases_are_put_where_they_were_said() {
        let spans = [(1.0, 3.0), (5.0, 7.0), (8.0, 9.0)];
        let spans = spans.map(|(start, end)| Span { start, end });
        let answers = vec![
            line("en", &["Cloud", "Code"]),
            Heard::default(),
            line("pl", &["to", "koniec"]),
        ];
        assert_eq!(main_language(&spans, &answers).as_deref(), Some("en"));
        let mut transcript = merged(&spans, answers);
        transcript.correct(&["Claude Code".to_owned()]);
        let whisper = Whisper {
            program: PathBuf::new(),
            model: PathBuf::new(),
            model_id: "tiny".to_owned(),
        };
        let listening = Listening {
            whisper,
            language: ANY_LANGUAGE.to_owned(),
            names: Vec::new(),
        };
        let value = transcript.into_value(&listening, Some(20.0));
        assert_eq!(
            value["words"][0],
            json!({ "text": "Claude", "start": 1, "end": 1.4, "p": 0.9 })
        );
        assert_eq!(value["words"][3]["end"], json!(8.9));
        assert_eq!(value["segments"][1]["words"], json!([2, 4]));
        assert_eq!(value["segments"][1]["end"], json!(9));
        assert_eq!(
            value["phrases"][0],
            json!({ "start": 1, "end": 3, "text": "Claude Code", "words": [0, 2] })
        );
        assert!(is_transcript(&value) && !has_old_times(&value));
        let mut old = value.clone();
        old.as_object_mut().unwrap().remove("placed");
        assert!(is_transcript(&old) && has_old_times(&old));
        let mut whole = value.clone();
        whole.as_object_mut().unwrap().remove("phrases");
        assert!(!is_transcript(&whole));
    }

    #[test]
    fn only_folders_nobody_uses_are_forgotten() {
        let own = process::id();
        let old = Some(SystemTime::now() - Duration::from_secs(7200));
        assert!(!is_forgotten(&format!("{own}-a1B2c3"), old));
        assert!(is_forgotten("2147483646-a1B2c3", None));
        assert!(is_forgotten("a1B2c3", old));
        assert!(!is_forgotten("a1B2c3", Some(SystemTime::now())));
        assert!(!is_forgotten("something-else", old));
    }

    #[test]
    fn a_wav_says_how_long_it_is() {
        let file = wav(&[1, 0, 2, 0]);
        assert_eq!(file.len(), 48);
        assert_eq!(&file[40..], &[4, 0, 0, 0, 1, 0, 2, 0]);
        assert_eq!(&file[24..28], &16_000_u32.to_le_bytes());
    }
}
