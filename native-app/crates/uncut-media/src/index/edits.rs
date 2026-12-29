//! An edit list, as far as it only moves a track: a delay, then one start in the media.

use crate::MediaError;
use crate::index::Sample;
use crate::isobmff::{be16, be32, be64, damaged, descendant, is_version1};
use crate::time::{MediaTime, lcm};

const MAX_EDITS: usize = 1000;
const NORMAL_SPEED: u16 = 1;

pub struct Shift {
    delay: MediaTime,
    media_start: i64,
}

struct Edit {
    duration: u64,
    /// -1 for an empty edit, which only delays the track.
    media_start: i64,
    speed: u16,
}

impl Shift {
    pub fn read(trak: &[u8], movie_scale: u32) -> Result<Self, MediaError> {
        let mut delay = 0_u64;
        let mut start = None;
        for edit in edits(trak)? {
            match (edit.media_start, edit.speed) {
                (-1, _) if start.is_none() => delay = delay.saturating_add(edit.duration),
                (media_start, NORMAL_SPEED) if media_start != -1 && start.is_none() => {
                    start = Some(media_start);
                }
                _ => return Err(MediaError::unsupported("a track with several edits")),
            }
        }
        let delay = i64::try_from(delay).map_err(|_| damaged("an endless delay"))?;
        Ok(Self {
            delay: MediaTime::new(delay, movie_scale),
            media_start: start.unwrap_or(0),
        })
    }

    /// Moves the samples and returns their time scale, a finer one when the delay needs it.
    pub fn apply(&self, samples: &mut [Sample], track_scale: u32) -> Result<u32, MediaError> {
        let delay = self.delay.plus(MediaTime::ZERO);
        let exact_scale = u32::try_from(lcm(track_scale, delay.scale()));
        let scale = exact_scale.unwrap_or(track_scale);
        let delay_ticks = if exact_scale.is_ok() {
            i128::from(delay.ticks()) * i128::from(scale / delay.scale())
        } else {
            (delay.seconds() * f64::from(scale)).round() as i128
        };
        let finer = i128::from(scale / track_scale);
        for sample in samples {
            let media = i128::from(sample.shown) - i128::from(self.media_start);
            sample.shown = i64::try_from(media * finer + delay_ticks)
                .map_err(|_| damaged("a frame outside of time"))?;
            sample.duration = u32::try_from(i128::from(sample.duration) * finer)
                .map_err(|_| damaged("an endless frame"))?;
        }
        Ok(scale)
    }
}

fn edits(trak: &[u8]) -> Result<Vec<Edit>, MediaError> {
    let Some(elst) = descendant(trak, &[b"edts", b"elst"]) else {
        return Ok(Vec::new());
    };
    let is_wide = is_version1(elst);
    let width = if is_wide { 20 } else { 12 };
    let count = be32(elst, 4).map_or(usize::MAX, |count| count as usize);
    let table = (count <= MAX_EDITS)
        .then(|| elst.get(8..8 + count * width))
        .flatten()
        .ok_or_else(|| damaged("an edit list that doesn't fit"))?;
    let edits = table.chunks_exact(width).map(|row| read_edit(row, is_wide));
    edits
        .collect::<Option<_>>()
        .ok_or_else(|| damaged("an edit list that doesn't fit"))
}

fn read_edit(row: &[u8], is_wide: bool) -> Option<Edit> {
    Some(if is_wide {
        Edit {
            duration: be64(row, 0)?,
            media_start: be64(row, 8)? as i64,
            speed: be16(row, 16)?,
        }
    } else {
        Edit {
            duration: be32(row, 0)?.into(),
            media_start: i64::from(be32(row, 4)? as i32),
            speed: be16(row, 8)?,
        }
    })
}
