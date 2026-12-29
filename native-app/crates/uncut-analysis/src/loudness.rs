//! One pass over the first sound of a file: how loud it is (EBU R128), where it's silent, and its
//! level every 10 ms, which tells where words start and end.

use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::{Map, Value, json};
use uncut_compat::json::number;
use uncut_compat::number::{parse, round};
use uncut_core::Envelope;
use uncut_core::transcript::Stretch;
use uncut_media::tools::follow;

use crate::job::{AnalysisError, Job};
use crate::messages::{duration_in, is_no_stream, out_time_in, pattern, unreadable};

/// Silence is quieter than this, in dBFS.
pub const SILENCE_DB: f64 = -40.0;
/// It lasts at least this long, in seconds.
pub const LEAST_SILENCE: f64 = 0.3;

const LIMIT: Duration = Duration::from_secs(30 * 60);
const PCM_RATE: usize = 16_000;
/// Levels a second.
pub(crate) const LEVEL_RATE: usize = 100;

static SILENCE_START: LazyLock<Regex> =
    pattern!(r"(?i)silence_start:\s*(-?[0-9.]+(?:e[-+]?[0-9]+)?)");
static SILENCE_END: LazyLock<Regex> = pattern!(r"(?i)silence_end:\s*(-?[0-9.]+(?:e[-+]?[0-9]+)?)");
static SUMMARY: LazyLock<Regex> = pattern!(r"\bSummary:");
static HEADING: LazyLock<Regex> = pattern!(r"^\s*\S[^:]*:\s*$");
static INTEGRATED: LazyLock<Regex> = pattern!(r"^\s*I:\s*(\S+)\s*LUFS");
static RANGE: LazyLock<Regex> = pattern!(r"^\s*LRA:\s*(\S+)\s*LU\b");
static PEAK: LazyLock<Regex> = pattern!(r"^\s*Peak:\s*(\S+)\s*dBFS");

/// The loudness, silences and levels of the first sound of a file.
pub fn measure_loudness(path: &Path, job: &mut Job) -> Result<Value, AnalysisError> {
    let mut command = job.tools.ffmpeg_measuring(path, &[])?;
    let graph = format!(
        "[0:a:0]asplit=2[m][e];\
         [m]silencedetect=noise={SILENCE_DB}dB:d={LEAST_SILENCE},\
         ebur128=peak=true:framelog=quiet[mo];\
         [e]aresample={PCM_RATE},aformat=sample_fmts=s16:channel_layouts=mono[eo]"
    );
    command.args(["-filter_complex", &graph]);
    command.args(["-map", "[mo]", "-f", "null", "-"]);
    command.args([
        "-map",
        "[eo]",
        "-f",
        "s16le",
        "-acodec",
        "pcm_s16le",
        "pipe:1",
    ]);

    let mut log = LoudnessLog::default();
    let mut levels = Levels::new(PCM_RATE / LEVEL_RATE);
    let mut decoded = 0.0;
    let reins = job.reins(LIMIT);
    let ended = follow(
        command,
        &reins,
        &mut |bytes| levels.add(bytes),
        &mut |line| match out_time_in(line) {
            Some(seconds) => {
                decoded = seconds;
                job.has_reached(seconds, log.length);
            }
            None => log.read(line),
        },
    )?;
    if ended.code != 0 {
        return if is_no_stream(&ended.messages) {
            Ok(without_sound())
        } else {
            let why = unreadable("sound", ended.code, &ended.messages);
            Err(AnalysisError::Failed(why))
        };
    }
    let end = if decoded > 0.0 {
        Some(decoded)
    } else {
        job.seconds.or(log.length)
    };
    let envelope = Envelope::new(LEVEL_RATE as f64, levels.finish());
    Ok(log.finish(end, &envelope))
}

pub(crate) fn without_sound() -> Value {
    json!({ "hasAudio": false })
}

/// The level of every few samples, in dBFS, of sound that comes in pieces of 16 bit samples.
pub(crate) struct Levels {
    samples_each: usize,
    db: Vec<f32>,
    sum: f64,
    count: usize,
    odd: Option<u8>,
}

impl Levels {
    pub fn new(samples_each: usize) -> Self {
        Self {
            samples_each,
            db: Vec::new(),
            sum: 0.0,
            count: 0,
            odd: None,
        }
    }

    pub fn add(&mut self, bytes: &[u8]) {
        let mut odd = self.odd.take();
        each_sample(bytes, &mut odd, |sample| {
            let sample = f64::from(sample) / 32768.0;
            self.sum += sample * sample;
            self.count += 1;
            if self.count == self.samples_each {
                self.end_level();
            }
        });
        self.odd = odd;
    }

    fn end_level(&mut self) {
        if self.count > 0 {
            let level = 10.0 * (self.sum / self.count as f64 + 1e-12).log10();
            self.db.push(level as f32);
        }
        self.sum = 0.0;
        self.count = 0;
    }

    pub fn finish(mut self) -> Vec<f32> {
        self.end_level();
        self.db
    }
}

/// Hands on 16 bit samples of sound that comes in pieces of any length.
pub(crate) fn each_sample(mut bytes: &[u8], odd: &mut Option<u8>, mut sample: impl FnMut(i16)) {
    if let Some(low) = *odd
        && let [high, rest @ ..] = bytes
    {
        sample(i16::from_le_bytes([low, *high]));
        *odd = None;
        bytes = rest;
    }
    let (pairs, rest) = bytes.as_chunks::<2>();
    for pair in pairs {
        sample(i16::from_le_bytes(*pair));
    }
    if let [low] = rest {
        *odd = Some(*low);
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Section {
    #[default]
    None,
    Integrated,
    Range,
    TruePeak,
    Other,
}

/// What silencedetect and ebur128 say.
#[derive(Default)]
struct LoudnessLog {
    /// From the head of the input, in seconds.
    length: Option<f64>,
    open: Option<f64>,
    silences: Vec<Stretch>,
    is_summary: bool,
    section: Section,
    integrated: Option<f64>,
    range: Option<f64>,
    peak: Option<f64>,
}

impl LoudnessLog {
    fn read(&mut self, line: &str) {
        if let Some(start) = SILENCE_START.captures(line) {
            self.open = Some(parse(&start[1]).max(0.0));
        } else if let Some(end) = SILENCE_END.captures(line) {
            let start = self.open.take().unwrap_or(0.0);
            self.silences.push(Stretch::new(start, parse(&end[1])));
        } else if SUMMARY.is_match(line) {
            self.is_summary = true;
        } else if self.is_summary {
            self.read_summary(line);
        } else if self.length.is_none() {
            self.length = duration_in(line);
        }
    }

    fn read_summary(&mut self, line: &str) {
        let level = |pattern: &Regex| {
            let found = pattern.captures(line)?;
            Some(parse(&found[1]).is_finite().then(|| parse(&found[1])))
        };
        if line.contains("Integrated loudness:") {
            self.section = Section::Integrated;
        } else if line.contains("Loudness range:") {
            self.section = Section::Range;
        } else if line.contains("True peak:") {
            self.section = Section::TruePeak;
        } else if HEADING.is_match(line) {
            self.section = Section::Other;
        } else {
            let (pattern, found) = match self.section {
                Section::Integrated => (&INTEGRATED, &mut self.integrated),
                Section::Range => (&RANGE, &mut self.range),
                Section::TruePeak => (&PEAK, &mut self.peak),
                Section::None | Section::Other => return,
            };
            if let Some(level) = level(pattern) {
                *found = level;
            }
        }
    }

    /// `end`: where the sound ends. A silence that is still open lasts until then.
    fn finish(mut self, end: Option<f64>, envelope: &Envelope) -> Value {
        if let Some((start, end)) = self.open.zip(end).filter(|(start, end)| end > start) {
            self.silences.push(Stretch::new(start, end));
        }
        let level = |level: Option<f64>| level.map_or(Value::Null, number);
        let ranges = self.silences.iter().map(|silence| {
            json!({ "start": milliseconds(silence.start), "end": milliseconds(silence.end) })
        });
        let mut result = Map::new();
        result.insert("hasAudio".to_owned(), true.into());
        if let Some(end) = end {
            result.insert("seconds".to_owned(), milliseconds(end));
        }
        result.insert("integratedLufs".to_owned(), level(self.integrated));
        result.insert("loudnessRangeLu".to_owned(), level(self.range));
        result.insert("truePeakDbtp".to_owned(), level(self.peak));
        let silence = json!({
            "thresholdDb": number(SILENCE_DB),
            "minSeconds": number(LEAST_SILENCE),
            "ranges": ranges.collect::<Value>(),
        });
        result.insert("silence".to_owned(), silence);
        result.insert("envelope".to_owned(), envelope.to_stored());
        result.into()
    }
}

/// Seconds to a thousandth.
pub(crate) fn milliseconds(seconds: f64) -> Value {
    number(to_millisecond(seconds))
}

pub(crate) fn to_millisecond(seconds: f64) -> f64 {
    round(seconds * 1000.0) / 1000.0
}

/// Whether a cached value is what this analysis finds.
pub(crate) fn is_loudness(result: &Value) -> bool {
    let is_level = |key: &str| result[key].is_null() || result[key].is_number();
    let silence = &result["silence"];
    let ranges = silence["ranges"].as_array();
    match result["hasAudio"].as_bool() {
        None => false,
        Some(false) => true,
        Some(true) => {
            [
                "seconds",
                "integratedLufs",
                "loudnessRangeLu",
                "truePeakDbtp",
            ]
            .into_iter()
            .all(is_level)
                && silence["thresholdDb"].is_number()
                && silence["minSeconds"].is_number()
                && ranges.is_some_and(|ranges| {
                    let is_range = |range: &Value| Stretch::from_value(range).is_some();
                    ranges.iter().all(is_range)
                })
                && result
                    .get("envelope")
                    .is_none_or(|stored| Envelope::from_stored(stored).is_some())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silences_and_the_summary_are_read() {
        let mut log = LoudnessLog::default();
        let lines = [
            "  Duration: 00:00:10.00, start: 0.0",
            "[silencedetect @ 0x1] silence_start: -0.01",
            "[silencedetect @ 0x1] silence_end: 1.2345 | silence_duration: 1.2",
            "[silencedetect @ 0x1] silence_start: 9",
            "[Parsed_ebur128_2 @ 0x1] Summary:",
            "",
            "  Integrated loudness:",
            "    I:         -23.4 LUFS",
            "    Threshold: -33.6 LUFS",
            "  Loudness range:",
            "    LRA:         5.0 LU",
            "  True peak:",
            "    Peak:       -inf dBFS",
        ];
        for line in lines {
            log.read(line);
        }
        assert_eq!(log.length, Some(10.0));
        let result = log.finish(Some(10.0), &Envelope::new(100.0, vec![-20.0]));
        assert_eq!(result["integratedLufs"], json!(-23.4));
        assert_eq!(result["loudnessRangeLu"], json!(5));
        assert_eq!(result["truePeakDbtp"], Value::Null);
        let expected = json!([{ "start": 0, "end": 1.235 }, { "start": 9, "end": 10 }]);
        assert_eq!(result["silence"]["ranges"], expected);
        assert!(is_loudness(&result));
    }

    #[test]
    fn levels_dont_depend_on_how_the_sound_is_cut() {
        let sound: Vec<u8> = (0..1000_i16).flat_map(|i| (i * 30).to_le_bytes()).collect();
        let levels = |piece: usize| {
            let mut levels = Levels::new(160);
            sound.chunks(piece).for_each(|piece| levels.add(piece));
            levels.finish()
        };
        assert_eq!(levels(7), levels(2000));
        assert_eq!(levels(1).len(), 7);
    }
}
