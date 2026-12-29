use std::thread;

use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded, unbounded};
use uncut_media::{MediaError, SoundInfo, SoundSource};

use super::stereo::to_stereo;

/// Samples decoded at a time.
const CHUNK: usize = 2048;
/// Chunks that wait to be read, 340 ms at 48 kHz. ffmpeg stands still while they do.
const WAITING: usize = 8;
/// As many of a sound that is decoded in long parts, one of which takes a moment.
const WAITING_FOR_PARTS: usize = 64;
/// What stays readable behind the last read, in seconds: an edit while playing goes back this far.
const KEPT: f64 = 0.5;
/// How far ahead of what it has a reader goes on in place of a jump, in seconds.
const READ_ON: f64 = 1.0;

/// A stretch of a decoded file that moves along, filled ahead by a thread of its own.
#[derive(Debug)]
pub struct Reader {
    info: SoundInfo,
    jumps: Sender<Jump>,
    chunks: Receiver<Chunk>,
    turn: u32,
    /// The place in the file of the first sample held. Before the file's start there's silence.
    start: i64,
    held: Vec<[f32; 2]>,
    has_ended: bool,
    /// How much stays behind the last read. None for all of it.
    kept: Option<usize>,
    last_read: i64,
}

struct Jump {
    turn: u32,
    at: u64,
}

struct Chunk {
    turn: u32,
    sound: Result<Vec<[f32; 2]>, MediaError>,
    is_last: bool,
}

impl Reader {
    /// Starts to decode at `from`.
    pub fn new(source: Box<dyn SoundSource>, from: i64) -> Self {
        Self::with(source, from, WAITING)
    }

    /// Of a source that is slow now and then, since it reads its file in long parts.
    pub fn of_parts(source: Box<dyn SoundSource>, from: i64) -> Self {
        Self::with(source, from, WAITING_FOR_PARTS)
    }

    fn with(source: Box<dyn SoundSource>, from: i64, waiting: usize) -> Self {
        let info = source.info();
        let (jumps, asked) = unbounded();
        let (send, chunks) = bounded(waiting);
        thread::Builder::new()
            .name("uncut-sound-source".into())
            .spawn(move || decode(source, &asked, &send))
            .expect("a thread for a sound");
        let mut reader = Self {
            info,
            jumps,
            chunks,
            turn: 0,
            start: 0,
            held: Vec::new(),
            has_ended: false,
            kept: Some((KEPT * f64::from(info.rate)) as usize),
            last_read: from,
        };
        reader.jump(from);
        reader
    }

    /// Keeps as much behind the last read as lasts equally long at another speed.
    pub fn keeping_for(mut self, speed: f64) -> Self {
        let kept = KEPT * f64::from(self.info.rate) * speed.max(1.0);
        self.kept = self.kept.map(|_| kept as usize);
        self
    }

    /// Never lets go of what it has read.
    pub fn keeping_everything(mut self) -> Self {
        self.kept = None;
        self
    }

    pub fn keeps_everything(&self) -> bool {
        self.kept.is_none()
    }

    /// Where the last read began.
    pub fn last_read(&self) -> i64 {
        self.last_read
    }

    pub fn rate(&self) -> u32 {
        self.info.rate
    }

    /// Whether it gets to a place without starting anew.
    pub fn is_near(&self, place: i64) -> bool {
        let ahead = (READ_ON * f64::from(self.info.rate)) as i64;
        place >= self.start && (self.kept.is_none() || place <= self.end() + ahead)
    }

    /// `count` samples from a place on, silence before the file's start and after its end. Waits
    /// for the decoder.
    pub fn read(&mut self, from: i64, count: usize) -> Result<&[[f32; 2]], MediaError> {
        if !self.is_near(from) {
            self.jump(from);
        }
        let to = from + count as i64;
        while self.end() < to {
            if self.has_ended {
                self.held.resize((to - self.start) as usize, [0.0; 2]);
            } else {
                self.take_chunk()?;
            }
        }
        self.let_go(from);
        self.last_read = from;
        Ok(&self.held[(from - self.start) as usize..][..count])
    }

    fn end(&self) -> i64 {
        self.start + self.held.len() as i64
    }

    fn jump(&mut self, from: i64) {
        self.turn += 1;
        self.held.clear();
        self.held.resize((-from).max(0) as usize, [0.0; 2]);
        self.start = from;
        self.has_ended = false;
        let at = from.max(0) as u64;
        let turn = self.turn;
        // A decoder that is gone shows when its chunks are asked for.
        let _ = self.jumps.send(Jump { turn, at });
    }

    fn take_chunk(&mut self) -> Result<(), MediaError> {
        let Ok(chunk) = self.chunks.recv() else {
            self.has_ended = true;
            return Ok(());
        };
        if chunk.turn == self.turn {
            self.has_ended = chunk.is_last;
            self.held.extend(chunk.sound?);
        }
        Ok(())
    }

    fn let_go(&mut self, from: i64) {
        let Some(kept) = self.kept else {
            return;
        };
        let passed = (from - self.start) as usize;
        if passed > 2 * kept {
            self.held.drain(..passed - kept);
            self.start = from - kept as i64;
        }
    }
}

/// Decodes on from the last jump until the reader is gone.
fn decode(mut source: Box<dyn SoundSource>, jumps: &Receiver<Jump>, chunks: &Sender<Chunk>) {
    let channels = usize::from(source.info().channels);
    let mut interleaved = vec![0.0; CHUNK * channels];
    while let Ok(jump) = jumps.recv() {
        let mut jump = newest(jumps, jump);
        loop {
            let sound = source
                .read(jump.at, &mut interleaved)
                .map(|count| to_stereo(channels, &interleaved[..count * channels]));
            let count = sound.as_ref().map_or(0, Vec::len);
            let is_last = count < CHUNK;
            let turn = jump.turn;
            let chunk = Chunk {
                turn,
                sound,
                is_last,
            };
            if chunks.send(chunk).is_err() {
                return;
            }
            jump.at += count as u64;
            match jumps.try_recv() {
                Ok(later) => jump = newest(jumps, later),
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) if is_last => break,
                Err(TryRecvError::Empty) => {}
            }
        }
    }
}

fn newest(jumps: &Receiver<Jump>, jump: Jump) -> Jump {
    jumps.try_iter().last().unwrap_or(jump)
}
