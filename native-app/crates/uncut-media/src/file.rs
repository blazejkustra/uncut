use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::{f64, fmt};

use serde_json::Value;
use tempfile::NamedTempFile;

use crate::bytes::{ByteSource, FileBytes};
use crate::colour::{Colour, Hdr};
use crate::frame::{PixelLayout, Rotation};
use crate::index::VideoIndex;
use crate::probe::{self, Probe};
use crate::remote::{Reach, RemoteBytes};
use crate::sound::{PipeSound, SoundInfo, SoundSource};
use crate::source::SourceInfo;
use crate::tools::Tools;
use crate::{MediaError, MediaKind, MediaTime, Rate};

/// Guessed for a stream that doesn't tell: the most H.264 allows at full HD, plus one.
const UNKNOWN_REFERENCES: u64 = 5;
const UNKNOWN_RATE: Rate = Rate { num: 30, den: 1 };

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MediaAddress {
    File(PathBuf),
    /// Read by byte ranges. Never handed to ffmpeg, which may open only files and pipes (D219).
    /// With a token it is on the server the user connected to, else on the internet.
    Url {
        url: String,
        token: Option<Token>,
    },
}

/// Goes into a request header, to the host of the address alone.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Token(pub String);

impl fmt::Debug for Token {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("Token")
    }
}

/// An opened file with its index.
pub struct MediaFile {
    address: MediaAddress,
    place: Place,
    tools: Tools,
    probe: Probe,
    index: Option<VideoIndex>,
    stream: PictureStream,
    info: Option<SourceInfo>,
    sound: OnceLock<Option<SoundInfo>>,
}

enum Place {
    File(PathBuf, FileBytes),
    Remote {
        bytes: Box<RemoteBytes>,
        /// Made when a tool that opens only files needs it.
        copy: OnceLock<Result<NamedTempFile, MediaError>>,
    },
}

/// What has to be known to read the pictures with ffmpeg.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PictureStream {
    pub layout: PixelLayout,
    /// The time ffmpeg gives to the beginning of the file, which counts as 0.
    pub origin: MediaTime,
    /// ffmpeg 7 counts what the encoder of a Matroska's sound added in front as time before 0.
    /// Nobody hears it, so 0 is where such a file begins.
    pub has_time_before_zero: bool,
    /// ffmpeg makes the turns and flips that a `Rotation` can't express.
    pub is_turned_by_ffmpeg: bool,
}

impl MediaFile {
    /// Reads the tables once, no pixels and no sound. Blocks on the file.
    pub fn open(address: &MediaAddress, tools: &Tools) -> Result<Arc<Self>, MediaError> {
        let (place, probe) = match address {
            MediaAddress::File(path) => {
                let probe = probe::probe_file(tools, path)?;
                (Place::File(path.clone(), FileBytes::open(path)?), probe)
            }
            MediaAddress::Url { url, token } => {
                let reach = match token {
                    Some(_) => Reach::OwnServer,
                    None => Reach::Public,
                };
                Self::open_remote(url, token.clone(), reach, tools)?
            }
        };
        Self::with(address.clone(), place, probe, tools)
    }

    /// A file on a server that the usual rules wouldn't reach.
    #[cfg(feature = "test-support")]
    pub fn open_for_test(url: &str, tools: &Tools) -> Result<Arc<Self>, MediaError> {
        let address = MediaAddress::Url {
            url: url.into(),
            token: None,
        };
        let (place, probe) = Self::open_remote(url, None, Reach::LoopbackAsPublic, tools)?;
        Self::with(address, place, probe, tools)
    }

    /// Movies with an index stay where they are. Of anything else ffmpeg needs all of it.
    fn open_remote(
        url: &str,
        token: Option<Token>,
        reach: Reach,
        tools: &Tools,
    ) -> Result<(Place, Probe), MediaError> {
        let bytes = Box::new(RemoteBytes::open(url, token, reach)?);
        if let Ok(probe) = probe::probe_headers(&*bytes)
            && probe.kind == MediaKind::Video
            && VideoIndex::read(&*bytes).is_ok()
        {
            let copy = OnceLock::new();
            return Ok((Place::Remote { bytes, copy }, probe));
        }
        let copy = bytes.copy()?;
        let probe = probe::probe_file(tools, copy.path())?;
        let copy = OnceLock::from(Ok(copy));
        Ok((Place::Remote { bytes, copy }, probe))
    }

    fn with(
        address: MediaAddress,
        place: Place,
        probe: Probe,
        tools: &Tools,
    ) -> Result<Arc<Self>, MediaError> {
        let mut file = Self {
            address,
            place,
            tools: tools.clone(),
            index: None,
            stream: PictureStream {
                layout: PixelLayout::Rgba8,
                origin: MediaTime::ZERO,
                has_time_before_zero: false,
                is_turned_by_ffmpeg: probe.mirrored,
            },
            info: None,
            sound: OnceLock::new(),
            probe,
        };
        match file.probe.kind {
            MediaKind::Audio => {}
            MediaKind::Image => file.info = still_info(&file.probe),
            MediaKind::Video => file.read_video()?,
        }
        Ok(Arc::new(file))
    }

    fn read_video(&mut self) -> Result<(), MediaError> {
        if let Ok(index) = VideoIndex::read(self.bytes()) {
            self.stream.layout = pipe_layout(index.entry.bit_depth, index.entry.has_alpha);
            self.info = Some(index_info(&index, &self.probe));
            self.index = Some(index);
            return Ok(());
        }
        let path = self.local_path()?.to_path_buf();
        let answer = probe::streams(&self.tools, &path)
            .ok_or_else(|| MediaError::unreadable("ffprobe can't read its pictures"))?;
        let picture = probe::main_picture(&answer)
            .ok_or_else(|| MediaError::unsupported("it has no pictures"))?;
        let begin = seconds(&answer["format"]["start_time"]);
        self.stream.has_time_before_zero = begin < MediaTime::ZERO;
        self.stream.origin = begin.max(MediaTime::ZERO);
        self.stream.layout = pipe_layout(
            probe::colour_of_stream(picture)
                .and_then(|colour| colour.bit_depth)
                .unwrap_or(8.0) as u8,
            has_alpha(picture),
        );
        let mut info = stream_info(&self.probe, picture);
        if info.colour.hdr() == Some(Hdr::Pq) {
            info.mastering_peak = probe::mastering_peak(&self.tools, &path, picture);
        }
        self.info = Some(info);
        Ok(())
    }

    pub fn address(&self) -> &MediaAddress {
        &self.address
    }

    /// Where tools that open only files find it. Fetches all of a file on a server, once.
    pub fn local_path(&self) -> Result<&Path, MediaError> {
        match &self.place {
            Place::File(path, _) => Ok(path),
            Place::Remote { bytes, copy } => match copy.get_or_init(|| bytes.copy()) {
                Ok(copy) => Ok(copy.path()),
                Err(error) => Err(error.clone()),
            },
        }
    }

    pub fn probe(&self) -> &Probe {
        &self.probe
    }

    /// `None` for a file without pictures. A still has one frame that lasts for ever.
    pub fn info(&self) -> Option<&SourceInfo> {
        self.info.as_ref()
    }

    /// `None` for a file without sound.
    pub fn sound(self: &Arc<Self>) -> Result<Option<Box<dyn SoundSource>>, MediaError> {
        if !self.probe.has_audio || self.probe.kind == MediaKind::Image {
            return Ok(None);
        }
        let path = self.local_path()?;
        let info = match self.sound.get() {
            Some(info) => *info,
            None => {
                let info = PipeSound::describe(&self.tools, path, self.sound_origin())?;
                *self.sound.get_or_init(|| info)
            }
        };
        let Some(info) = info else {
            return Ok(None);
        };
        let sound = PipeSound::at_media_time(&self.tools, path, info, self.sound_origin());
        Ok(Some(Box::new(sound)))
    }

    /// The times of an index are those of the file. ffmpeg counts any other file from where its
    /// first stream begins.
    fn sound_origin(&self) -> Option<MediaTime> {
        let has_file_times = self.index.is_some() || self.stream.has_time_before_zero;
        has_file_times.then_some(MediaTime::ZERO)
    }

    /// Whether tools that read the file have to be told where its 0 is.
    pub(crate) fn has_time_before_zero(&self) -> bool {
        self.stream.has_time_before_zero
    }

    pub fn index(&self) -> Option<&VideoIndex> {
        self.index.as_ref()
    }

    pub fn bytes(&self) -> &dyn ByteSource {
        match &self.place {
            Place::File(_, bytes) => bytes,
            Place::Remote { bytes, .. } => &**bytes,
        }
    }

    pub(crate) fn has_alpha(&self) -> bool {
        self.index
            .as_ref()
            .map_or(self.stream.layout == PixelLayout::Rgba8, |index| {
                index.entry.has_alpha
            })
    }

    pub(crate) fn stream(&self) -> PictureStream {
        self.stream
    }

    /// What a decoder of this file holds besides the frames it has given out: the pictures others
    /// refer to, those waiting for their turn, and the one being made.
    pub fn reference_bytes(&self) -> u64 {
        let Some(info) = &self.info else {
            return 0;
        };
        let held = self.index.as_ref().map_or(UNKNOWN_REFERENCES, |index| {
            u64::from(index.entry.reference_frames) + index.reorder_depth() as u64 + 1
        });
        held * self.stream.layout.frame_bytes(info.size)
    }
}

fn pipe_layout(bit_depth: u8, has_alpha: bool) -> PixelLayout {
    match (has_alpha, bit_depth) {
        (true, _) => PixelLayout::Rgba8,
        (false, ..=8) => PixelLayout::I420,
        (false, _) => PixelLayout::I420P10,
    }
}

fn index_info(index: &VideoIndex, probe: &Probe) -> SourceInfo {
    let first = index.first_shown();
    SourceInfo {
        size: index.entry.size,
        rotation: index.rotation,
        colour: index.entry.frame_colour(),
        mastering_peak: index.mastering_peak,
        rate: rate_of(probe),
        first: index.start(first),
        end: index.end(index.len() - 1),
        frames: (index.len() - first) as u64,
    }
}

fn stream_info(probe: &Probe, picture: &Value) -> SourceInfo {
    let rate = rate_of(probe);
    let length = probe.duration_seconds.unwrap_or(0.0);
    let is_full_range = picture["color_range"] == "pc";
    let names = probe.colour.as_ref();
    let mut info = SourceInfo {
        size: (probe.width.unwrap_or(0), probe.height.unwrap_or(0)),
        rotation: rotation_of(probe),
        colour: names.map_or_else(Colour::default, |names| {
            Colour::from_names(names, is_full_range)
        }),
        mastering_peak: None,
        rate,
        first: MediaTime::ZERO,
        end: MediaTime::from_seconds(length),
        frames: (length * rate.per_second()).round().max(1.0) as u64,
    };
    if probe.mirrored && matches!(probe.rotation, Some(90 | 270)) {
        info.size = (info.size.1, info.size.0);
    }
    info
}

fn still_info(probe: &Probe) -> Option<SourceInfo> {
    let mut size = (probe.width?, probe.height?);
    if probe.mirrored && matches!(probe.rotation, Some(90 | 270)) {
        size = (size.1, size.0);
    }
    Some(SourceInfo {
        size,
        rotation: rotation_of(probe),
        colour: Colour::SRGB,
        mastering_peak: None,
        rate: Rate { num: 1, den: 1 },
        first: MediaTime::ZERO,
        end: MediaTime::FOREVER,
        frames: 1,
    })
}

fn rotation_of(probe: &Probe) -> Rotation {
    if probe.mirrored {
        return Rotation::None;
    }
    probe
        .rotation
        .and_then(Rotation::from_degrees)
        .unwrap_or_default()
}

fn rate_of(probe: &Probe) -> Rate {
    let rate = probe.fps.as_deref().and_then(Rate::parse);
    rate.unwrap_or(UNKNOWN_RATE)
}

fn has_alpha(picture: &Value) -> bool {
    let format = picture["pix_fmt"].as_str().unwrap_or_default();
    [
        "yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya8", "ya16",
    ]
    .iter()
    .any(|start| format.starts_with(start))
}

fn seconds(text: &Value) -> MediaTime {
    let seconds = text.as_str().and_then(|text| text.parse::<f64>().ok());
    MediaTime::from_seconds(seconds.unwrap_or(0.0))
}
