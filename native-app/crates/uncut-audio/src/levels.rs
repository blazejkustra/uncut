use std::collections::HashMap;

use uncut_model::Id;

/// Of a stretch of a track's sound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Level {
    /// The loudest sample, by side.
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    /// How far the compressors went down, 0 or less.
    pub reduction_db: f32,
}

impl Level {
    pub fn of(sound: &[[f32; 2]]) -> Self {
        let mut peak = [0.0_f32; 2];
        let mut power = [0.0_f32; 2];
        for sample in sound {
            for side in 0..2 {
                peak[side] = peak[side].max(sample[side].abs());
                power[side] += sample[side] * sample[side];
            }
        }
        let count = sound.len().max(1) as f32;
        Self {
            peak,
            rms: power.map(|power| (power / count).sqrt()),
            reduction_db: 0.0,
        }
    }

    /// Of several stretches of the same length together.
    fn of_all(levels: impl Iterator<Item = Self>) -> Self {
        let (mut all, mut count) = (Self::default(), 0.0_f32);
        for level in levels {
            count += 1.0;
            for side in 0..2 {
                all.peak[side] = all.peak[side].max(level.peak[side]);
                all.rms[side] += level.rms[side] * level.rms[side];
            }
            all.reduction_db = all.reduction_db.min(level.reduction_db);
        }
        all.rms = all.rms.map(|power| (power / count.max(1.0)).sqrt());
        all
    }
}

/// Of the whole mix.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Meters {
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    /// How far the limiter went down, 0 or less.
    pub reduction_db: f32,
    /// Of the last 400 ms. `None` in silence, and until something measures it.
    pub momentary_lufs: Option<f32>,
}

impl Meters {
    fn as_level(&self) -> Level {
        Level {
            peak: self.peak,
            rms: self.rms,
            reduction_db: self.reduction_db,
        }
    }
}

impl From<Level> for Meters {
    fn from(level: Level) -> Self {
        Self {
            peak: level.peak,
            rms: level.rms,
            reduction_db: level.reduction_db,
            momentary_lufs: None,
        }
    }
}

/// How loud a part of the mix is.
#[derive(Clone, Debug, PartialEq)]
pub struct Levels {
    /// The first sample of its last block.
    pub sample: u64,
    pub master: Meters,
    /// By track, after its fader.
    pub tracks: HashMap<Id, Level>,
}

impl Levels {
    /// Of blocks that follow each other. None for no blocks.
    pub fn together(blocks: &[&Self]) -> Option<Self> {
        let last = blocks.last()?;
        let master = Level::of_all(blocks.iter().map(|block| block.master.as_level()));
        let of_track = |id: &Id| {
            let levels = blocks.iter().map(|block| block.tracks.get(id));
            Level::of_all(levels.map(|level| level.copied().unwrap_or_default()))
        };
        let tracks = blocks.iter().flat_map(|block| block.tracks.keys());
        Some(Self {
            sample: last.sample,
            master: Meters {
                momentary_lufs: last.master.momentary_lufs,
                ..master.into()
            },
            tracks: tracks.map(|id| (id.clone(), of_track(id))).collect(),
        })
    }
}
