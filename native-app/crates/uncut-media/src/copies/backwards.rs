//! The parts of videos that reversed clips show, last frame first and with their sound, in the size
//! of the original. ffmpeg holds all it reverses in memory, so it gets one piece at a time.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, iter};

use uncut_compat::trouble;
use uncut_store::folder_in_project;

use super::leftovers::TEMPORARY;
use super::{keep_on_disk, run_telling};
use crate::cache::file_key;
use crate::pipe::with_libx264;
use crate::tools::{AS_MP4, Input, Reins, Tools};
use crate::{MediaAddress, MediaError, MediaFile, Rate};

/// The most decoded pictures of one piece.
const PIECE_BYTES: f64 = 512e6;
/// 4:4:4 with alpha and 16 bits, the most a source decodes to.
const PIXEL_BYTES: f64 = 8.0;
const LONGEST_PIECE: f64 = 10.0;
const UNKNOWN_SIZE: (u32, u32) = (3840, 2160);

/// Frames `from..to` of a media, counted at the rate of the project, backwards.
#[derive(Clone, Debug, PartialEq)]
pub struct BackwardsCopy {
    pub project: PathBuf,
    pub media_id: String,
    pub path: PathBuf,
    /// `file_key` of the file that the copy stands for.
    pub key: String,
    pub from: u64,
    pub to: u64,
    /// Frames a second of the project.
    pub fps: f64,
    pub source: BackwardsSource,
}

/// What the project knows about the media.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BackwardsSource {
    pub size: Option<(u32, u32)>,
    pub fps: Option<f64>,
    pub has_sound: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Piece {
    from: u64,
    to: u64,
}

impl BackwardsCopy {
    pub fn folder(project: &Path) -> PathBuf {
        project.join(".cache/reversed")
    }

    pub fn name(&self) -> String {
        name(&self.media_id, &self.key, self.from, self.to)
    }

    /// Where the finished copy is, if there is one.
    pub fn find(&self) -> Option<PathBuf> {
        find(&self.project, &self.media_id, &self.key, self.from, self.to)
    }

    /// The last one first, the order in which they are played.
    fn pieces(&self) -> Vec<Piece> {
        let (width, height) = self.source.size.unwrap_or(UNKNOWN_SIZE);
        let picture = f64::from(width) * f64::from(height) * PIXEL_BYTES;
        let seconds = (PIECE_BYTES / (picture * self.source_fps())).min(LONGEST_PIECE);
        let length = ((seconds * self.fps) as u64).max(1);
        let starts = iter::successors(Some(self.from), |from| Some(from + length));
        let mut pieces: Vec<_> = starts
            .take_while(|from| *from < self.to)
            .map(|from| Piece {
                from,
                to: self.to.min(from + length),
            })
            .collect();
        pieces.reverse();
        pieces
    }

    fn source_fps(&self) -> f64 {
        self.source.fps.filter(|fps| *fps > 0.0).unwrap_or(self.fps)
    }
}

fn name(media_id: &str, key: &str, from: u64, to: u64) -> String {
    format!("{media_id}--{key}--{from}-{to}.mp4")
}

fn find(project: &Path, media_id: &str, key: &str, from: u64, to: u64) -> Option<PathBuf> {
    let copy = BackwardsCopy::folder(project).join(name(media_id, key, from, to));
    copy.is_file().then_some(copy)
}

/// The finished copy of a part of the file as it is now, if there is one.
pub fn find_backwards_copy(
    project: &Path,
    media_id: &str,
    path: &Path,
    from: u64,
    to: u64,
) -> Option<PathBuf> {
    find(project, media_id, &file_key(path).ok()?, from, to)
}

/// Makes the copy and tells how many of its steps are done. Blocks.
pub fn make_backwards_copy(
    tools: &Tools,
    copy: &BackwardsCopy,
    reins: &Reins,
    on_step: &mut dyn FnMut(usize, usize),
) -> Result<PathBuf, MediaError> {
    tools.ffmpeg()?;
    let folder = folder_in_project(&copy.project, BackwardsCopy::folder(&copy.project))
        .map_err(|error| MediaError::unreadable(trouble::reason(&error)))?;
    let work = tempfile::Builder::new()
        .prefix(&format!(
            ".{}{TEMPORARY}{}-",
            copy.name(),
            std::process::id()
        ))
        .tempdir_in(&folder)?;
    let file = MediaFile::open(&MediaAddress::File(copy.path.clone()), tools);
    let work = Work {
        tools,
        copy,
        has_time_before_zero: file.is_ok_and(|file| file.has_time_before_zero()),
        reins,
        folder: work.path(),
    };
    let whole = work.run(on_step)?;
    if file_key(&copy.path)? != copy.key {
        return Err(MediaError::unreadable(
            "The footage changed while it was being reversed.",
        ));
    }
    keep_on_disk(&whole)?;
    let finished = folder.join(copy.name());
    fs::rename(whole, &finished)?;
    Ok(finished)
}

struct Work<'a> {
    tools: &'a Tools,
    copy: &'a BackwardsCopy,
    has_time_before_zero: bool,
    reins: &'a Reins,
    /// Goes when the work ends, however it ends.
    folder: &'a Path,
}

impl Work<'_> {
    fn run(&self, on_step: &mut dyn FnMut(usize, usize)) -> Result<PathBuf, MediaError> {
        let pieces = self.copy.pieces();
        let kinds = if self.copy.source.has_sound { 2 } else { 1 };
        let steps = pieces.len() * kinds + 1;
        let mut done = 0;
        let mut step = || {
            done += 1;
            on_step(done, steps);
        };
        let (mut pictures, mut sounds) = (Vec::new(), Vec::new());
        for (number, piece) in pieces.iter().copied().enumerate() {
            pictures.push(self.turn_pictures(piece, number)?);
            step();
            if self.copy.source.has_sound {
                sounds.push(self.turn_sound(piece, number)?);
                step();
            }
        }
        let whole = self.join(&pieces, &pictures, &sounds)?;
        step();
        Ok(whole)
    }

    fn turn_pictures(&self, piece: Piece, number: usize) -> Result<PathBuf, MediaError> {
        let to = self.folder.join(format!("v{number}.mp4"));
        if cfg!(target_os = "macos") {
            let turned = self.run_one(self.pictures(piece, &["-hwaccel", "videotoolbox"], &to)?);
            if matches!(turned, Ok(()) | Err(MediaError::Cancelled)) {
                return turned.map(|()| to);
            }
        }
        self.run_one(self.pictures(piece, &[], &to)?)?;
        Ok(to)
    }

    /// The pictures that begin in the piece: half a picture earlier, a time that was rounded can't
    /// miss one. `-t` counts from the first picture it finds, so the filter sets the end.
    fn pictures(&self, piece: Piece, decoder: &[&str], to: &Path) -> Result<Command, MediaError> {
        let picture = 1.0 / self.copy.source_fps();
        let from = (self.seconds(piece.from) - picture / 2.0).max(0.0);
        let length = (self.seconds(piece.to) - picture / 2.0 - from).max(0.001);
        let input = self
            .input(from, length + picture)
            .with(decoder.iter().copied());
        let software = with_libx264(self.tools);
        let encoder = match software {
            Some(_) => "-c:v libx264 -preset veryfast -crf 14",
            None => "-c:v h264_videotoolbox -allow_sw 1 -q:v 74",
        };
        let mut command = software
            .as_ref()
            .unwrap_or(self.tools)
            .ffmpeg_reading(input)?;
        command
            .args(["-map", "0:v:0", "-an", "-vf"])
            .arg(format!(
                "trim=end={length},reverse,setpts=PTS-STARTPTS,format=yuv420p"
            ))
            .args(encoder.split(' '))
            .args("-threads 2 -g 10 -bf 0 -fps_mode passthrough -f mp4".split(' '));
        if self.has_time_before_zero {
            // This ffmpeg also keeps the thousandths of a second that a Matroska's times are in.
            let rate = Rate::of(self.copy.source_fps());
            command.args(["-enc_time_base", &format!("{}/{}", rate.den, rate.num)]);
        }
        command.arg(to);
        Ok(command)
    }

    /// The part of the original that begins at `from` and takes `length` seconds.
    fn input(&self, from: f64, length: f64) -> Input {
        let input = Input::new(&self.copy.path).with(["-v", "error"]);
        let input = match self.has_time_before_zero {
            true => input.with(["-seek_timestamp", "1"]),
            false => input,
        };
        input.with(["-ss", &from.to_string(), "-t", &length.to_string()])
    }

    /// Exactly as long as the piece, with silence where the sound is shorter.
    fn turn_sound(&self, piece: Piece, number: usize) -> Result<PathBuf, MediaError> {
        let to = self.folder.join(format!("a{number}.wav"));
        let length = self.seconds(piece.to - piece.from);
        let input = self.input(self.seconds(piece.from), length);
        let mut command = self.tools.ffmpeg_reading(input)?;
        command
            .args(["-map", "0:a:0", "-vn", "-af"])
            .arg(format!(
                "aresample=48000,aformat=channel_layouts=stereo,apad=whole_dur={length},\
                 atrim=duration={length},areverse"
            ))
            .args(["-c:a", "pcm_s16le", "-f", "wav"])
            .arg(&to);
        self.run_one(command)?;
        Ok(to)
    }

    fn join(
        &self,
        pieces: &[Piece],
        pictures: &[PathBuf],
        sounds: &[PathBuf],
    ) -> Result<PathBuf, MediaError> {
        let to = self.folder.join("whole.mp4");
        let mut lists = vec![self.list(pieces, pictures, "v.txt")?];
        if !sounds.is_empty() {
            lists.push(self.list(pieces, sounds, "a.txt")?);
        }
        let mut command = self.tools.ffmpeg_joining(&lists)?;
        command.args(["-map", "0:v:0", "-c:v", "copy", "-tag:v", "avc1"]);
        if !sounds.is_empty() {
            command.args("-map 1:a:0 -c:a aac -aac_coder fast -b:a 192k".split(' '));
        }
        command.args(AS_MP4.split(' ')).arg(&to);
        self.run_one(command)?;
        Ok(to)
    }

    /// The names stand beside the list, so nothing in the path of the project needs care. ffmpeg 7
    /// finds a file of pictures one picture too short, so the list says how long each is.
    fn list(&self, pieces: &[Piece], files: &[PathBuf], name: &str) -> Result<PathBuf, MediaError> {
        let names = files.iter().filter_map(|file| file.file_name()?.to_str());
        let lines: String = names
            .zip(pieces)
            .map(|(name, piece)| {
                let seconds = self.seconds(piece.to - piece.from);
                format!("file '{name}'\nduration {seconds}\n")
            })
            .collect();
        let list = self.folder.join(name);
        fs::write(&list, lines)?;
        Ok(list)
    }

    fn run_one(&self, command: Command) -> Result<(), MediaError> {
        run_telling(command, self.reins, &mut |_| {})
    }

    fn seconds(&self, frame: u64) -> f64 {
        frame as f64 / self.copy.fps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(from: u64, to: u64, size: (u32, u32), fps: f64) -> BackwardsCopy {
        BackwardsCopy {
            project: "/p".into(),
            media_id: "m".into(),
            path: "/p/a.mp4".into(),
            key: "0123456789ab".into(),
            from,
            to,
            fps: 30.0,
            source: BackwardsSource {
                size: Some(size),
                fps: Some(fps),
                has_sound: false,
            },
        }
    }

    fn ends(copy: &BackwardsCopy) -> Vec<(u64, u64)> {
        let pieces = copy.pieces().into_iter();
        pieces.map(|piece| (piece.from, piece.to)).collect()
    }

    #[test]
    fn pieces_are_short_enough_for_the_memory_and_come_last_first() {
        let small = copy(5, 700, (640, 360), 30.0);
        assert_eq!(ends(&small), [(559, 700), (282, 559), (5, 282)]);
        let large = copy(0, 30, (3840, 2160), 60.0);
        assert_eq!(ends(&large)[..2], [(27, 30), (24, 27)]);
        let enormous = copy(3, 5, (16000, 9000), 60.0);
        assert_eq!(ends(&enormous), [(4, 5), (3, 4)]);
    }

    #[test]
    fn the_name_is_the_one_of_the_typescript_app() {
        assert_eq!(copy(3, 45, (1, 1), 1.0).name(), "m--0123456789ab--3-45.mp4");
    }
}
