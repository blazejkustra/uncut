use std::process::Command;
use std::sync::Arc;

use super::showinfo::{FrameTime, FrameTimes};
use crate::frame::{Alpha, PixelLayout, Pixels, Plane};
use crate::probe::image_input;
use crate::source::SourceInfo;
use crate::time::MediaTime;
use crate::tools::{Input, Piece, ToolStream, Tools};
use crate::{Frame, FrameReader, MediaError, MediaFile, MediaKind, Read};

/// Without an index nobody knows where the frame before a time starts. ffmpeg is asked for
/// frames from this much earlier on, and again from further back when that was too late.
const MARGINS: [f64; 3] = [0.15, 2.0, 20.0];
/// Jumping ahead by less than this reads on. A new ffmpeg takes about as long.
const SHORT_JUMP: f64 = 0.5;

/// The length of a file without an index is an estimate. The last frame is looked for a little
/// after it.
const PAST_THE_END: MediaTime = MediaTime::new(1, 2);

/// Frames of one file from an ffmpeg that runs from the asked time to the end.
pub(super) struct PipeReader {
    tools: Tools,
    file: Arc<MediaFile>,
    info: SourceInfo,
    layout: PixelLayout,
    size: Option<(u32, u32)>,
    is_size_new: bool,
    target: MediaTime,
    /// Which of `MARGINS` the running ffmpeg was started with.
    margin: usize,
    run: Option<Run>,
}

struct Run {
    stream: ToolStream,
    times: FrameTimes,
    /// The time from which ffmpeg was asked for frames.
    from: MediaTime,
    /// Read, but its end isn't known before the next one's start.
    held: Option<Picture>,
    has_ended: bool,
    buffer: Vec<u8>,
}

struct Picture {
    time: FrameTime,
    planes: Vec<Plane>,
}

impl PipeReader {
    pub fn new(tools: Tools, file: Arc<MediaFile>) -> Result<Self, MediaError> {
        let info = file
            .info()
            .ok_or_else(|| MediaError::unsupported("it has no pictures"))?
            .clone();
        if file.probe().container == "svg" {
            return Err(MediaError::unsupported("an SVG is drawn, not decoded"));
        }
        if info.size.0 == 0 || info.size.1 == 0 {
            return Err(MediaError::unreadable("its pictures have no size"));
        }
        Ok(Self {
            layout: file.stream().layout,
            tools,
            file,
            info,
            size: None,
            is_size_new: false,
            target: MediaTime::ZERO,
            margin: 0,
            run: None,
        })
    }

    pub fn info(&self) -> &SourceInfo {
        &self.info
    }

    pub fn frame_bytes(&self) -> u64 {
        self.layout.frame_bytes(self.info.size)
    }

    fn is_still(&self) -> bool {
        self.file.probe().kind == MediaKind::Image
    }

    fn output_size(&self) -> (u32, u32) {
        self.size.unwrap_or(self.info.size)
    }

    fn start(&mut self) -> Result<(), MediaError> {
        self.run = None;
        let from = self
            .target
            .minus(MediaTime::from_seconds(MARGINS[self.margin]));
        let stream = ToolStream::start(self.command(from)?)?;
        self.is_size_new = false;
        self.run = Some(Run {
            stream,
            times: FrameTimes::default(),
            from,
            held: None,
            has_ended: false,
            buffer: vec![0; self.layout.frame_bytes(self.output_size()) as usize],
        });
        Ok(())
    }

    fn command(&self, from: MediaTime) -> Result<Command, MediaError> {
        let mut input = if self.is_still() {
            image_input(self.file.local_path()?)
        } else {
            let start = self.key_frame_before(from);
            Input::new(self.file.local_path()?).with([
                "-copyts",
                "-noaccurate_seek",
                "-seek_timestamp",
                "1",
                "-ss",
                &format!("{start:.6}"),
            ])
        };
        // An ffmpeg before 7.1 can't be told, and does the same.
        if self.tools.ffmpeg_explains("long", &["-apply_cropping"]) {
            input = input.with(["-apply_cropping", "codec"]);
        }
        if !self.file.stream().is_turned_by_ffmpeg {
            input = input.with(["-noautorotate"]);
        }
        let mut command = self.tools.ffmpeg_reading(input)?;
        command
            .args(["-v", "info", "-an", "-sn", "-dn", "-map_metadata", "-1"])
            .args(["-vf", &self.filters(from), "-fps_mode", "passthrough"])
            .args(["-f", "rawvideo", "-threads", "2"]);
        if self.is_still() {
            command.args(["-frames:v", "1"]);
        }
        command.arg("pipe:1");
        Ok(command)
    }

    /// Where ffmpeg has to start decoding, in the file's own seconds.
    fn key_frame_before(&self, from: MediaTime) -> f64 {
        let Some(index) = self.file.index() else {
            return from.plus(self.file.stream().origin).seconds();
        };
        let sync = index.decode_start(index.frame_at(from));
        index.start(index.rank_of(sync)).seconds()
    }

    fn filters(&self, from: MediaTime) -> String {
        let (width, height) = self.output_size();
        let range = if self.info.colour.is_full_range {
            "pc"
        } else {
            "tv"
        };
        let matrix = self.info.colour.scaler_matrix(self.info.size);
        let kept = format!(
            ":in_range={range}:out_range={range}:in_color_matrix={matrix}:out_color_matrix={matrix}"
        );
        let (scale, format) = match self.layout {
            PixelLayout::I420 => (kept, "yuv420p"),
            PixelLayout::I420P10 => (kept, "yuv420p10le"),
            _ if self.is_still() => (String::new(), "rgba"),
            _ => (format!(":in_color_matrix={matrix}"), "rgba"),
        };
        let picture = format!(
            "scale={width}:{height}:flags=bicubic{scale},format={format},showinfo=checksum=0"
        );
        if self.is_still() {
            return picture;
        }
        let from = from.plus(self.file.stream().origin).seconds();
        format!("select='gte(t,{from:.6})',{picture}")
    }

    fn frame(&self, picture: Picture, end: MediaTime) -> Frame {
        Frame {
            start: picture.time.start,
            end,
            size: self.output_size(),
            source_size: self.info.size,
            rotation: self.info.rotation,
            layout: self.layout,
            colour: self.info.colour,
            mastering_peak: self.info.mastering_peak,
            alpha: match self.layout {
                PixelLayout::Rgba8 => Alpha::Straight,
                _ => Alpha::Opaque,
            },
            pixels: Pixels::Memory(picture.planes),
        }
    }

    fn origin(&self) -> MediaTime {
        self.file.stream().origin
    }

    /// The end of the last frame: what it says itself, or the file, or the usual length.
    fn last_end(&self, time: FrameTime) -> MediaTime {
        if self.is_still() {
            return MediaTime::FOREVER;
        }
        let length = time.duration.unwrap_or_else(|| self.info.rate.picture());
        let end = time.start.plus(length);
        if self.info.end > end {
            self.info.end
        } else {
            end
        }
    }
}

impl FrameReader for PipeReader {
    fn start_at(&mut self, at: MediaTime) -> Result<(), MediaError> {
        let next = self
            .run
            .as_ref()
            .and_then(|run| run.held.as_ref())
            .map(|held| held.time.start);
        let is_ahead = next
            .is_some_and(|next| next <= at && at.minus(next) < MediaTime::from_seconds(SHORT_JUMP));
        self.target = at.min(self.info.end.plus(PAST_THE_END));
        if !is_ahead || self.is_size_new {
            self.margin = 0;
            self.run = None;
        }
        Ok(())
    }

    fn next(&mut self, stop: &dyn Fn() -> bool) -> Result<Read, MediaError> {
        let origin = self.origin();
        if self.is_size_new
            && let Some(held) = self.run.take().and_then(|run| run.held)
        {
            self.target = held.time.start;
        }
        loop {
            if self.run.is_none() {
                self.start()?;
            }
            let layout = self.layout;
            let size = self.output_size();
            let is_still = self.is_still();
            let Some(run) = &mut self.run else {
                return Ok(Read::Stopped);
            };
            if run.held.is_none() && !run.has_ended {
                let Some(first) = run.picture(layout, size, origin, is_still, stop)? else {
                    return Ok(Read::Stopped);
                };
                let is_too_late = first
                    .as_ref()
                    .is_none_or(|first| first.time.start > self.target);
                let from = run.from;
                run.held = first;
                if is_too_late && self.margin + 1 < MARGINS.len() && from > self.info.first {
                    self.margin += 1;
                    self.run = None;
                    continue;
                }
            }
            let Some(held) = run.held.take() else {
                return Ok(Read::End);
            };
            let following = if run.has_ended {
                None
            } else {
                match run.picture(layout, size, origin, is_still, stop)? {
                    Some(following) => following,
                    None => {
                        run.held = Some(held);
                        return Ok(Read::Stopped);
                    }
                }
            };
            let is_last = following.is_none();
            let end = match &following {
                Some(following) => following.time.start,
                None => self.last_end(held.time),
            };
            if let Some(run) = &mut self.run {
                run.held = following;
            }
            if end > self.target || is_last {
                return Ok(Read::Frame(self.frame(held, end)));
            }
        }
    }

    fn set_size(&mut self, size: Option<(u32, u32)>) {
        self.is_size_new |= size != self.size;
        self.size = size;
    }
}

impl Run {
    /// The next picture; nothing when `stop` said so, and `Some(None)` at the end.
    fn picture(
        &mut self,
        layout: PixelLayout,
        size: (u32, u32),
        origin: MediaTime,
        is_still: bool,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<Option<Picture>>, MediaError> {
        match self.stream.read(&mut self.buffer, stop)? {
            Piece::Stopped => return Ok(None),
            Piece::End(_) => {
                self.has_ended = true;
                self.times.read(&self.stream.take_messages()?);
                return if self.stream.failed() {
                    Err(self.problem())
                } else {
                    Ok(Some(None))
                };
            }
            Piece::Whole => {}
        }
        self.times.read(&self.stream.take_messages()?);
        let time = self
            .times
            .next()
            .ok_or_else(|| MediaError::Decoder("ffmpeg gave a frame without its time".into()))?;
        let start = if is_still {
            MediaTime::ZERO
        } else {
            time.start.minus(origin)
        };
        Ok(Some(Some(Picture {
            time: FrameTime { start, ..time },
            planes: split(&self.buffer, layout, size),
        })))
    }

    fn problem(&self) -> MediaError {
        let complaint = self.times.complaint().unwrap_or("ffmpeg stopped");
        MediaError::damaged(complaint)
    }
}

fn split(bytes: &[u8], layout: PixelLayout, size: (u32, u32)) -> Vec<Plane> {
    let mut rest = bytes;
    layout
        .planes(size)
        .iter()
        .map(|shape| {
            let (plane, after) = rest.split_at(shape.bytes() as usize);
            rest = after;
            Plane {
                bytes: plane.into(),
                stride: shape.row_bytes(),
            }
        })
        .collect()
}
