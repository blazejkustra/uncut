//! Raw pictures and raw sound into an ffmpeg that writes the file.

use std::ffi::OsString;
use std::io::{self, PipeWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::tools::{Group, Tools};
use crate::{EncodeSettings, Frame, FrameSink, MediaError, PixelLayout, Pixels};

/// Pictures that wait for ffmpeg.
const WAITING: usize = 2;
const EXIT_CHECK: Duration = Duration::from_millis(5);
const MOST_MESSAGES: usize = 64 * 1024;

pub(super) struct PipeSink {
    layout: PixelLayout,
    path: PathBuf,
    /// `None` once everything is written.
    inputs: Option<Inputs>,
    writers: Vec<JoinHandle<()>>,
    messages: Option<JoinHandle<String>>,
    next: u64,
    is_finished: bool,
    group: Group,
}

struct Inputs {
    pictures: SyncSender<Arc<Frame>>,
    /// Without a limit: the pictures have one, and the sound keeps in step with them.
    sound: Option<Sender<Vec<u8>>>,
}

impl PipeSink {
    pub fn start(
        ffmpeg: &Path,
        settings: &EncodeSettings,
        layout: PixelLayout,
        arguments: &[OsString],
    ) -> Result<Self, MediaError> {
        let mut command = Tools::new(Some(ffmpeg.to_path_buf()), None).ffmpeg_writing()?;
        let (width, height) = settings.size;
        let rate = settings.rate;
        command.args(["-f", "rawvideo", "-pix_fmt", pixel_format(layout)?]);
        command.arg("-s").arg(format!("{width}x{height}"));
        command.arg("-r").arg(format!("{}/{}", rate.num, rate.den));
        if layout == PixelLayout::I420 {
            command.args(["-color_range", "tv", "-colorspace", "bt709"]);
            command.args(["-color_primaries", "bt709", "-color_trc", "bt709"]);
        }
        command.args(["-protocol_whitelist", "pipe", "-i", "pipe:0"]);
        let (sound_reader, sound_writer) = io::pipe()?;
        if settings.sound {
            command.args(["-f", "f32le", "-ar", "48000", "-ac", "2"]);
            // ffmpeg prints nothing there, so its output is free to be a second input.
            command.args(["-protocol_whitelist", "pipe", "-i", "pipe:1"]);
            command.args(["-map", "0:v:0", "-map", "1:a:0"]);
        }
        command.args(arguments).arg(&settings.path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::from(sound_reader))
            .stderr(Stdio::piped());
        let mut group = Group::spawn(&mut command)
            .map_err(|error| MediaError::Encoder(format!("ffmpeg can't start: {error}")))?;
        // The command keeps the end that ffmpeg reads, and would keep it open.
        drop(command);
        let stdin = group.child.stdin.take();
        let stderr = group.child.stderr.take();
        let (Some(stdin), Some(stderr)) = (stdin, stderr) else {
            return Err(MediaError::Encoder("ffmpeg has no pipes".into()));
        };
        let (pictures, waiting_pictures) = sync_channel(WAITING);
        let mut writers = vec![spawn("uncut-pictures", move || {
            write_pictures(stdin, &waiting_pictures);
        })?];
        let sound = if settings.sound {
            let (sound, waiting_sound) = channel();
            writers.push(spawn("uncut-sound", move || {
                write_sound(sound_writer, &waiting_sound);
            })?);
            Some(sound)
        } else {
            None
        };
        Ok(Self {
            layout,
            path: settings.path.clone(),
            inputs: Some(Inputs { pictures, sound }),
            writers,
            messages: Some(spawn("uncut-messages", move || read_messages(stderr))?),
            next: 0,
            is_finished: false,
            group,
        })
    }

    /// ffmpeg has stopped reading, so it is ending. Says why.
    fn failure(&mut self) -> MediaError {
        self.inputs = None;
        let code = self.wait().unwrap_or(-1);
        let messages = self.messages.take().and_then(|reader| reader.join().ok());
        problem_in(&messages.unwrap_or_default(), code)
    }

    fn wait(&mut self) -> io::Result<i32> {
        loop {
            if let Some(code) = self.group.exit_code()? {
                return Ok(code);
            }
            thread::sleep(EXIT_CHECK);
        }
    }
}

impl FrameSink for PipeSink {
    fn layout(&self) -> PixelLayout {
        self.layout
    }

    fn frame(&mut self, index: u64, picture: Arc<Frame>) -> Result<(), MediaError> {
        if index != self.next {
            let next = self.next;
            return Err(MediaError::Encoder(format!(
                "picture {index} came for {next}"
            )));
        }
        self.next += 1;
        if !matches!(picture.pixels, Pixels::Memory(_)) || picture.layout != self.layout {
            return Err(MediaError::Encoder("the picture isn't in memory".into()));
        }
        let sent = self
            .inputs
            .as_ref()
            .is_some_and(|inputs| inputs.pictures.send(picture).is_ok());
        if sent { Ok(()) } else { Err(self.failure()) }
    }

    fn sound(&mut self, samples: &[[f32; 2]]) -> Result<(), MediaError> {
        let bytes = samples.as_flattened().iter();
        let bytes: Vec<u8> = bytes.flat_map(|sample| sample.to_le_bytes()).collect();
        let sent = self.inputs.as_ref().is_some_and(|inputs| {
            let sound = inputs.sound.as_ref();
            sound.is_none_or(|sound| sound.send(bytes).is_ok())
        });
        if sent { Ok(()) } else { Err(self.failure()) }
    }

    fn finish(mut self: Box<Self>) -> Result<(), MediaError> {
        self.inputs = None;
        for writer in self.writers.drain(..) {
            let _ = writer.join();
        }
        if self.wait()? != 0 {
            return Err(self.failure());
        }
        self.is_finished = true;
        Ok(())
    }
}

impl Drop for PipeSink {
    fn drop(&mut self) {
        if !self.is_finished {
            self.group.kill();
            // It may not have got as far as making the file.
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<JoinHandle<T>, MediaError> {
    Ok(thread::Builder::new().name(name.into()).spawn(work)?)
}

fn pixel_format(layout: PixelLayout) -> Result<&'static str, MediaError> {
    match layout {
        PixelLayout::I420 => Ok("yuv420p"),
        PixelLayout::Rgba16Float => Ok("rgbaf16le"),
        other => Err(MediaError::unsupported(format!("{other:?} for ffmpeg"))),
    }
}

/// Ends early when ffmpeg does. `failure` finds out why.
fn write_pictures(mut pipe: ChildStdin, pictures: &Receiver<Arc<Frame>>) {
    for picture in pictures {
        if write_planes(&mut pipe, &picture).is_err() {
            return;
        }
    }
}

fn write_planes(pipe: &mut ChildStdin, picture: &Frame) -> io::Result<()> {
    let Pixels::Memory(planes) = &picture.pixels else {
        return Ok(());
    };
    for (plane, shape) in planes.iter().zip(picture.layout.planes(picture.size)) {
        if plane.stride == shape.row_bytes() {
            pipe.write_all(&plane.bytes[..shape.bytes() as usize])?;
            continue;
        }
        for row in plane.bytes.chunks(plane.stride).take(shape.height as usize) {
            pipe.write_all(&row[..shape.row_bytes()])?;
        }
    }
    Ok(())
}

fn write_sound(mut pipe: PipeWriter, sound: &Receiver<Vec<u8>>) {
    for bytes in sound {
        if pipe.write_all(&bytes).is_err() {
            return;
        }
    }
}

/// The last ones, since the reason comes at the end.
pub(super) fn read_messages(mut pipe: impl Read) -> String {
    let (mut text, mut piece) = (Vec::new(), [0; 4096]);
    while let Ok(count) = pipe.read(&mut piece)
        && count > 0
    {
        text.extend_from_slice(&piece[..count]);
        let excess = text.len().saturating_sub(MOST_MESSAGES);
        text.drain(..excess);
    }
    String::from_utf8_lossy(&text).into_owned()
}

pub(super) fn problem_in(messages: &str, code: i32) -> MediaError {
    if messages.contains("No space left on device") {
        return MediaError::DiskFull;
    }
    let lines: Vec<_> = messages
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let last = lines[lines.len().saturating_sub(3)..].join(" ");
    let last: String = last.chars().take(600).collect();
    MediaError::Encoder(if last.is_empty() {
        format!("ffmpeg ended with {code}")
    } else {
        last
    })
}
