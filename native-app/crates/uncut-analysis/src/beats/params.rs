//! What the beats are tuned with.

pub(super) const SAMPLE_RATE: usize = 11_025;
/// Samples of one frame of the spectrogram, 46 ms.
pub(super) const WINDOW: usize = 512;
/// Samples from one frame to the next, 12 ms.
pub(super) const HOP: usize = 128;
/// Frames a second.
pub(super) const FRAME_RATE: f64 = SAMPLE_RATE as f64 / HOP as f64;

pub(super) const MIN_BPM: f64 = 60.0;
pub(super) const MAX_BPM: f64 = 200.0;
/// The tempo that is most likely, and how many octaves around it are likely too.
pub(super) const PRIOR_BPM: f64 = 120.0;
pub(super) const PRIOR_OCTAVES: f64 = 1.0;
/// How many multiples of a beat have to line up.
pub(super) const COMB: usize = 4;
/// Twice the tempo is taken when its pulse is at least this share of the slower one's.
pub(super) const HALF_PULSE: f64 = 0.6;
/// How much a beat away from the tempo costs.
pub(super) const TIGHTNESS: f64 = 100.0;

/// Bands count from this far under the loudest one lately, in dB. That peak falls by
/// `PEAK_DECAY` a frame. Without a floor a quiet hat after silence would be as big as a kick.
pub(super) const RANGE_DB: f64 = 35.0;
pub(super) const PEAK_DECAY: f64 = 0.999;
pub(super) const LEAST_FLOOR: f64 = 0.03;
/// Kicks and bass are below this, in Hz.
pub(super) const LOW_HZ: f64 = 200.0;
pub(super) const BANDS: f64 = 40.0;
pub(super) const BAND_LOW: f64 = 30.0;
pub(super) const BAND_HIGH: f64 = 5000.0;

/// An onset is the highest within this many seconds on both sides,
pub(super) const HIGHEST_WITHIN: f64 = 0.03;
/// above the mean of this stretch around it
pub(super) const MEAN_BEFORE: f64 = 0.1;
pub(super) const MEAN_AFTER: f64 = 0.07;
/// plus this share of the typical onset,
pub(super) const RISE: f64 = 0.07;
/// and at least this long after the last one.
pub(super) const LEAST_GAP: f64 = 0.03;

/// With a weaker pulse or fewer onsets there is no beat.
pub(super) const LEAST_CLARITY: f64 = 0.15;
pub(super) const LEAST_ONSETS: usize = 4;

/// The rise of a sound is highest this long before its attack, in seconds.
pub(super) const ONSET_LAG: f64 = 0.003;
