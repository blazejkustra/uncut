//! Decoded sound, through an ffmpeg pipe.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

use crate::tools::{Input, Piece, ToolStream, Tools};
use crate::{MediaError, MediaTime, probe};

mod shelf;

pub use shelf::SoundShelf;

/// How far before the asked sample a decode starts. The first packet after a jump lacks the one
/// it overlaps with, and would sound wrong.
const PREROLL_SECONDS: f64 = 0.15;
const DISCARD_SAMPLES: usize = 16 * 1024;

/// Decoded sound at the file's own rate. Belongs to one thread.
pub trait SoundSource: Send {
    fn info(&self) -> SoundInfo;
    /// Fills `into` with interleaved samples from `at` (samples per channel) and returns how many
    /// it got, fewer only at the end. Reading on is cheap, any other `at` seeks. Sample 0 is the
    /// first one heard at the media's time 0: the encoder's delay is cut off, and a track that
    /// begins late begins with silence. Blocks on the file.
    fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundInfo {
    pub rate: u32,
    pub channels: u16,
    /// Per channel, as the file's headers tell. The decoder may find a few more or fewer.
    pub samples: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SampleFormat {
    Float,
    /// 16 bits, for waveforms: each sample is a whole number of 32768ths.
    Whole,
}

impl SampleFormat {
    fn bytes(self) -> usize {
        match self {
            Self::Float => 4,
            Self::Whole => 2,
        }
    }

    fn arguments(self) -> [&'static str; 4] {
        match self {
            Self::Float => ["-f", "f32le", "-acodec", "pcm_f32le"],
            Self::Whole => ["-f", "s16le", "-acodec", "pcm_s16le"],
        }
    }

    fn decode(self, bytes: &[u8], into: &mut [f32]) {
        match self {
            Self::Float => {
                for (sample, bytes) in into.iter_mut().zip(bytes.as_chunks().0) {
                    *sample = f32::from_le_bytes(*bytes);
                }
            }
            Self::Whole => {
                for (sample, bytes) in into.iter_mut().zip(bytes.as_chunks().0) {
                    *sample = f32::from(i16::from_le_bytes(*bytes)) / 32768.0;
                }
            }
        }
    }
}

pub(crate) struct PipeSound {
    tools: Tools,
    path: PathBuf,
    info: SoundInfo,
    format: SampleFormat,
    /// Whether times are those written in the file. Else they count from its beginning.
    has_file_times: bool,
    /// Whether a track that begins late is filled up with silence.
    is_padded: bool,
    running: Option<Running>,
    /// ffmpeg found no sound track.
    lacks_sound: bool,
    bytes: Vec<u8>,
}

struct Running {
    stream: ToolStream,
    /// The sample per channel that comes next.
    next: u64,
    has_ended: bool,
}

impl PipeSound {
    /// What ffprobe says about the first sound track. `origin` is the time that counts as 0, or
    /// nothing for the beginning of the file.
    pub fn describe(
        tools: &Tools,
        path: &Path,
        origin: Option<MediaTime>,
    ) -> Result<Option<SoundInfo>, MediaError> {
        tools.ffprobe()?;
        let answer = probe::streams(tools, path)
            .ok_or_else(|| MediaError::unreadable("ffprobe can't read its sound"))?;
        let Some(stream) = probe::of_type(&answer, "audio").next() else {
            return Ok(None);
        };
        let format = &answer["format"];
        let origin = origin.map_or_else(|| number(&format["start_time"]), |at| Some(at.seconds()));
        let begin = number(&stream["start_time"]).unwrap_or(0.0) - origin.unwrap_or(0.0);
        let end = number(&stream["duration"])
            .map(|length| begin + length)
            .or_else(|| number(&format["duration"]))
            .unwrap_or(0.0);
        let rate = number(&stream["sample_rate"]).unwrap_or(0.0) as u32;
        let channels = stream["channels"].as_u64().unwrap_or(0) as u16;
        if rate == 0 || channels == 0 {
            return Err(MediaError::unreadable("its sound has no rate"));
        }
        Ok(Some(SoundInfo {
            rate,
            channels,
            samples: (end * f64::from(rate)).round().max(0.0) as u64,
        }))
    }

    pub fn at_media_time(
        tools: &Tools,
        path: &Path,
        info: SoundInfo,
        origin: Option<MediaTime>,
    ) -> Self {
        Self {
            tools: tools.clone(),
            path: path.to_path_buf(),
            info,
            format: SampleFormat::Float,
            has_file_times: origin.is_some(),
            is_padded: true,
            running: None,
            lacks_sound: false,
            bytes: Vec::new(),
        }
    }

    /// The sound a waveform is measured from: mono, 8 kHz, from its first sample on.
    pub fn for_waveform(tools: &Tools, path: &Path) -> Self {
        Self {
            tools: tools.clone(),
            path: path.to_path_buf(),
            info: SoundInfo {
                rate: 8000,
                channels: 1,
                samples: 0,
            },
            format: SampleFormat::Whole,
            has_file_times: false,
            is_padded: false,
            running: None,
            lacks_sound: false,
            bytes: Vec::new(),
        }
    }

    pub fn lacks_sound(&self) -> bool {
        self.lacks_sound
    }

    fn channels(&self) -> usize {
        self.info.channels.into()
    }

    /// Starts ffmpeg at a whole second, where time and sample number agree exactly, and skips the
    /// samples up to `at`.
    fn start(&mut self, at: u64) -> Result<(), MediaError> {
        self.running = None;
        let rate = f64::from(self.info.rate);
        let second = (at as f64 / rate - PREROLL_SECONDS).floor().max(0.0) as u64;
        let second = second.min(self.last_second());
        let stream = ToolStream::start(self.command(second)?)?;
        self.running = Some(Running {
            stream,
            next: second * u64::from(self.info.rate),
            has_ended: false,
        });
        let mut ignored = vec![0.0; DISCARD_SAMPLES * self.channels()];
        while let Some(running) = &self.running
            && running.next < at
        {
            let missing = (at - running.next).min(DISCARD_SAMPLES as u64) as usize;
            if self.read_on(&mut ignored[..missing * self.info.channels as usize])? < missing {
                break;
            }
        }
        Ok(())
    }

    /// Some formats begin again when they are sent past their end.
    fn last_second(&self) -> u64 {
        match self.info.samples {
            0 => u64::MAX,
            samples => (samples - 1) / u64::from(self.info.rate),
        }
    }

    fn command(&self, second: u64) -> Result<Command, MediaError> {
        let mut input = Input::new(&self.path);
        if second > 0 {
            if self.has_file_times {
                input = input.with(["-seek_timestamp", "1"]);
            }
            input = input.with(["-ss", &second.to_string()]);
        } else if self.has_file_times {
            // A jump to 0 would leave out the packet before it, and with it the first 1024 samples.
            input = input.with(["-copyts"]);
        }
        let mut command = self.tools.ffmpeg_reading(input)?;
        command.args(["-v", "error", "-map", "0:a:0", "-vn", "-sn", "-dn"]);
        if self.is_padded {
            command.args(["-af", "aresample=async=1:first_pts=0"]);
        }
        command
            .args(["-ac", &self.info.channels.to_string()])
            .args(["-ar", &self.info.rate.to_string()])
            .args(self.format.arguments())
            .arg("pipe:1");
        Ok(command)
    }

    /// Returns the samples per channel. After a decode that broke off, the next call fails.
    fn read_on(&mut self, into: &mut [f32]) -> Result<usize, MediaError> {
        let channels = self.channels();
        let Some(running) = &mut self.running else {
            return Ok(0);
        };
        if running.has_ended {
            return self.at_the_end();
        }
        self.bytes.resize(into.len() * self.format.bytes(), 0);
        let count = match running.stream.read(&mut self.bytes, &|| false)? {
            Piece::Whole => self.bytes.len(),
            Piece::End(count) => {
                running.has_ended = true;
                count
            }
            Piece::Stopped => 0,
        };
        self.format.decode(&self.bytes[..count], into);
        let samples = count / (self.format.bytes() * channels);
        running.next += samples as u64;
        if samples == 0 && running.has_ended {
            return self.at_the_end();
        }
        Ok(samples)
    }

    fn at_the_end(&mut self) -> Result<usize, MediaError> {
        let Some(running) = &mut self.running else {
            return Ok(0);
        };
        if !running.stream.failed() {
            return Ok(0);
        }
        let messages = running.stream.take_messages()?;
        self.lacks_sound |= says_no_sound(&messages);
        Err(MediaError::Decoder(last_line(&messages)))
    }
}

impl SoundSource for PipeSound {
    fn info(&self) -> SoundInfo {
        self.info
    }

    fn read(&mut self, at: u64, into: &mut [f32]) -> Result<usize, MediaError> {
        let is_next = self.running.as_ref().is_some_and(|it| it.next == at);
        if !is_next {
            self.start(at)?;
            if self.running.as_ref().is_some_and(|it| it.next < at) {
                return Ok(0);
            }
        }
        let whole = into.len() / self.channels() * self.channels();
        self.read_on(&mut into[..whole])
    }
}

fn says_no_sound(reason: &str) -> bool {
    let reason = reason.to_ascii_lowercase();
    reason.contains("matches no streams") || reason.contains("does not contain any stream")
}

pub(crate) fn last_line(messages: &str) -> String {
    let line = messages.lines().rev().find(|line| !line.trim().is_empty());
    line.unwrap_or("ffmpeg stopped without a word")
        .trim()
        .into()
}

fn number(value: &Value) -> Option<f64> {
    let number: f64 = value.as_str()?.parse().ok()?;
    number.is_finite().then_some(number)
}
