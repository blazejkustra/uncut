use std::collections::{BTreeSet, HashMap};
use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2, TAU};
use std::sync::Arc;

use uncut_compat::number::{pow, round};
use uncut_model::{Id, ModuleUse, Project, Track};

use super::DuckCurve;
use super::ducking::{duck_curves, duck_media, sorted};
use super::envelope::Envelope;
use super::mixer::sound_media;
use crate::params::Params;
use crate::timeline::Timeline;

const EQ: &str = "audio.eq";
const COMPRESSOR: &str = "audio.compressor";
const VOICE: &str = "audio.voice-enhance";
const DENOISE: &str = "audio.denoise";
const LIMITER: &str = "audio.limiter";

const DEFAULT_CEILING_DB: f64 = -1.0;
/// The noise a track is taken to have while nothing has measured it, in dBFS.
const DEFAULT_NOISE_DB: f64 = -40.0;
/// Of the windows of a recording, the share taken for pauses.
const PAUSES: f64 = 0.1;
/// An envelope hears a recording at 16 kHz, so wide noise reads lower than it is.
const NOISE_ABOVE_PAUSES_DB: f64 = 6.0;

/// One step of what a track's effects do to its sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Filter(Filter),
    Compressor(Compressor),
    Denoise(Denoise),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    LowCut,
    HighCut,
    LowShelf,
    Bell,
    HighShelf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Filter {
    pub kind: FilterKind,
    pub hz: f64,
    /// How narrow a bell is, and how sharp the edge of a cut. A shelf has none.
    pub q: f64,
    pub gain_db: f64,
}

/// With a hard knee, for both sides together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compressor {
    pub threshold_db: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub makeup_db: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Denoise {
    /// 0 to 1.
    pub amount: f64,
    /// The level of the noise, in dBFS.
    pub floor_db: f64,
}

/// `(b0 + b1 z⁻¹ + b2 z⁻²) / (1 + a1 z⁻¹ + a2 z⁻²)`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coefficients {
    pub b: [f64; 3],
    pub a: [f64; 2],
}

impl Filter {
    fn cut(kind: FilterKind, hz: f64) -> Stage {
        Stage::Filter(Self {
            kind,
            hz,
            q: FRAC_1_SQRT_2,
            gain_db: 0.0,
        })
    }

    fn boost(kind: FilterKind, hz: f64, q: f64, gain_db: f64) -> Stage {
        Stage::Filter(Self {
            kind,
            hz,
            q,
            gain_db,
        })
    }

    /// After the Audio EQ Cookbook, which the filters of ffmpeg and of browsers follow too.
    pub fn coefficients(&self, rate: f64) -> Coefficients {
        let turn = TAU * self.hz.min(rate / 2.0 - 1.0) / rate;
        let (sin, cos) = (libm::sin(turn), libm::cos(turn));
        let amp = pow(10.0, self.gain_db / 40.0);
        let alpha = sin / (2.0 * self.q);
        let (b, a) = match self.kind {
            FilterKind::LowCut => cut(1.0 + cos, -1.0, cos, alpha),
            FilterKind::HighCut => cut(1.0 - cos, 1.0, cos, alpha),
            FilterKind::Bell => (
                [1.0 + alpha * amp, -2.0 * cos, 1.0 - alpha * amp],
                [1.0 + alpha / amp, -2.0 * cos, 1.0 - alpha / amp],
            ),
            FilterKind::LowShelf => shelf(1.0, sin, cos, amp),
            FilterKind::HighShelf => shelf(-1.0, sin, cos, amp),
        };
        Coefficients {
            b: b.map(|part| part / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
        }
    }

    /// What it does to a tone, in dB.
    pub fn response_db(&self, rate: f64, hz: f64) -> f64 {
        let Coefficients { b, a } = self.coefficients(rate);
        let turn = TAU * hz / rate;
        let size = |[whole, one, two]: [f64; 3]| {
            let along = whole + one * libm::cos(turn) + two * libm::cos(2.0 * turn);
            let across = one * libm::sin(turn) + two * libm::sin(2.0 * turn);
            along * along + across * across
        };
        10.0 * libm::log10(size(b) / size([1.0, a[0], a[1]]))
    }
}

fn cut(level: f64, sign: f64, cos: f64, alpha: f64) -> ([f64; 3], [f64; 3]) {
    (
        [level / 2.0, sign * level, level / 2.0],
        [1.0 + alpha, -2.0 * cos, 1.0 - alpha],
    )
}

/// `side` is 1 for the low shelf and -1 for the high one. Both have a slope of 1.
fn shelf(side: f64, sin: f64, cos: f64, amp: f64) -> ([f64; 3], [f64; 3]) {
    let (more, less) = (amp + 1.0, amp - 1.0);
    let cos = side * cos;
    let slope = 2.0 * amp.sqrt() * (sin / SQRT_2);
    (
        [
            amp * (more - less * cos + slope),
            side * 2.0 * amp * (less - more * cos),
            amp * (more - less * cos - slope),
        ],
        [
            more + less * cos + slope,
            side * -2.0 * (less + more * cos),
            more + less * cos - slope,
        ],
    )
}

impl Compressor {
    /// What it makes of a steady level.
    pub fn level_db(&self, input_db: f64) -> f64 {
        let over = input_db - self.threshold_db;
        let held = if over > 0.0 {
            self.threshold_db + over / self.ratio
        } else {
            input_db
        };
        held + self.makeup_db
    }
}

impl Denoise {
    /// How far it takes the noise down.
    pub fn reduction_db(&self) -> f64 {
        6.0 + 24.0 * self.amount
    }
}

/// The steps of a track's effects, in the order of their list. `noise_db` is how loud its noise is,
/// None while that isn't known. Ducking is part of the volumes, and the limiter of the master.
pub fn track_stages(track: &Track, noise_db: Option<f64>) -> Vec<Stage> {
    let effects = track.mixer.iter().flat_map(|mixer| &mixer.effects);
    let effects = effects.flatten().filter(|effect| is_on(effect));
    let noise_db = noise_db.unwrap_or(DEFAULT_NOISE_DB);
    effects
        .flat_map(|effect| effect_stages(effect, noise_db))
        .collect()
}

fn is_on(effect: &ModuleUse) -> bool {
    effect.bypass != Some(true)
}

fn effect_stages(effect: &ModuleUse, noise_db: f64) -> Vec<Stage> {
    let params = Params::new(effect.params.as_ref());
    let amount = || params.number("amount", 0.0..=1.0, 0.5);
    match effect.module.as_str() {
        EQ => eq_stages(params),
        COMPRESSOR => compressor(params).into_iter().collect(),
        VOICE => voice_stages(amount()),
        DENOISE => vec![Stage::Denoise(Denoise {
            amount: amount(),
            floor_db: noise_db,
        })],
        _ => Vec::new(),
    }
}

/// A band without a gain is no step.
fn eq_stages(params: Params) -> Vec<Stage> {
    let gain = |key| params.number(key, -24.0..=24.0, 0.0);
    let boost =
        |kind, hz, q, gain_db| (gain_db != 0.0).then(|| Filter::boost(kind, hz, q, gain_db));
    let low_cut = params.optional_number("lowCutHz", 20.0..=1000.0);
    let high_cut = params.optional_number("highCutHz", 1000.0..=20_000.0);
    let low_hz = params.number("lowHz", 20.0..=1000.0, 120.0);
    let mid_hz = params.number("midHz", 100.0..=10_000.0, 1000.0);
    let mid_q = params.number("midQ", 0.1..=10.0, 1.0);
    let high_hz = params.number("highHz", 1000.0..=16_000.0, 8000.0);
    let stages = [
        low_cut.map(|hz| Filter::cut(FilterKind::LowCut, hz)),
        boost(FilterKind::LowShelf, low_hz, 1.0, gain("lowGainDb")),
        boost(FilterKind::Bell, mid_hz, mid_q, gain("midGainDb")),
        boost(FilterKind::HighShelf, high_hz, 1.0, gain("highGainDb")),
        high_cut.map(|hz| Filter::cut(FilterKind::HighCut, hz)),
    ];
    stages.into_iter().flatten().collect()
}

fn compressor(params: Params) -> Option<Stage> {
    let compressor = Compressor {
        threshold_db: params.number("thresholdDb", -60.0..=0.0, -18.0),
        ratio: params.number("ratio", 1.0..=20.0, 3.0),
        attack_ms: params.number("attackMs", 1.0..=500.0, 10.0),
        release_ms: params.number("releaseMs", 10.0..=1000.0, 150.0),
        makeup_db: params.number("makeupDb", 0.0..=24.0, 0.0),
    };
    let does_nothing = compressor.ratio == 1.0 && compressor.makeup_db == 0.0;
    (!does_nothing).then_some(Stage::Compressor(compressor))
}

/// Less rumble, more presence, and a gentle compressor.
fn voice_stages(amount: f64) -> Vec<Stage> {
    let rounded = |value: f64| round(value * 1000.0) / 1000.0;
    vec![
        Filter::cut(FilterKind::LowCut, 80.0),
        Filter::boost(FilterKind::Bell, 3500.0, 0.9, rounded(2.0 + 4.0 * amount)),
        Stage::Compressor(Compressor {
            threshold_db: -20.0,
            ratio: rounded(1.5 + 2.0 * amount),
            attack_ms: 10.0,
            release_ms: 150.0,
            makeup_db: rounded(1.0 + 2.0 * amount),
        }),
    ]
}

/// The level the peaks of the whole mix are held under. None when the limiter is bypassed. A
/// project that doesn't name a limiter has one.
pub fn limiter_ceiling_db(project: &Project) -> Option<f64> {
    let master = project.master.as_ref();
    let effects = master.and_then(|master| master.effects.as_deref());
    let mut effects = effects.unwrap_or_default().iter();
    let Some(own) = effects.find(|effect| effect.module == LIMITER) else {
        return Some(DEFAULT_CEILING_DB);
    };
    let params = Params::new(own.params.as_ref());
    is_on(own).then(|| params.number("ceilingDb", -12.0..=0.0, DEFAULT_CEILING_DB))
}

/// What the loudness of its media adds to the mix of a project.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Measured {
    /// By the track that is ducked.
    pub ducking: HashMap<Id, DuckCurve>,
    /// How loud the noise is of each track that has it removed, where that is known. In dBFS.
    pub noise_db: HashMap<Id, f64>,
}

impl Measured {
    /// `envelopes` gives the loudness of a media that has been measured.
    pub fn of(timeline: &Timeline, envelopes: &dyn Fn(&str) -> Option<Arc<Envelope>>) -> Self {
        let project = timeline.project();
        let cleaned = project.tracks.iter().filter(|track| is_cleaned(track));
        let noise = cleaned.filter_map(|track| {
            let noise_db = track_noise_db(project, track, envelopes)?;
            Some((track.id.clone(), noise_db))
        });
        Self {
            noise_db: noise.collect(),
            ducking: duck_curves(timeline, envelopes),
        }
    }
}

fn is_cleaned(track: &Track) -> bool {
    let effects = track.mixer.iter().flat_map(|mixer| &mixer.effects);
    let mut effects = effects.flatten();
    effects.any(|effect| effect.module == DENOISE && is_on(effect))
}

/// That of its quietest recording.
fn track_noise_db(
    project: &Project,
    track: &Track,
    envelopes: &dyn Fn(&str) -> Option<Arc<Envelope>>,
) -> Option<f64> {
    let sounding = track.items.iter().filter_map(|item| {
        sound_media(project, item)?;
        envelopes(item.media.as_ref()?)
    });
    let noise = sounding.filter_map(|envelope| noise_db(&envelope));
    noise.reduce(f64::min)
}

/// None for a file without sound.
fn noise_db(envelope: &Envelope) -> Option<f64> {
    let mut levels = envelope.db.clone();
    levels.sort_by(f32::total_cmp);
    let pause = levels.get((levels.len() as f64 * PAUSES).floor() as usize)?;
    let noise = (f64::from(*pause) + NOISE_ABOVE_PAUSES_DB).clamp(-80.0, -20.0);
    Some(round(noise * 10.0) / 10.0)
}

/// The media whose noise has to be measured for a project's noise removal.
pub fn denoise_media(project: &Project) -> Vec<Id> {
    let cleaned = project.tracks.iter().filter(|track| is_cleaned(track));
    let media = cleaned.flat_map(|track| {
        let sounding = track.items.iter();
        sounding.filter_map(|item| Some(sound_media(project, item)?.id.clone()))
    });
    sorted(media.collect())
}

/// The media whose loudness the mix of a project needs.
pub fn measured_media(timeline: &Timeline) -> Vec<Id> {
    let mut media: BTreeSet<_> = duck_media(timeline).into_iter().collect();
    media.extend(denoise_media(timeline.project()));
    sorted(media)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn track(effects: serde_json::Value) -> Track {
        let project = json!({
            "format": "uncut/0", "name": "a", "media": [],
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "tracks": [{
                "id": "a", "kind": "audio", "name": "a", "items": [],
                "mixer": { "effects": effects },
            }],
        });
        let project = Project::from_file_text(&project.to_string()).unwrap();
        (*project.tracks[0]).clone()
    }

    #[test]
    fn steps_come_in_the_order_of_the_list_without_what_is_off() {
        let track = track(json!([
            { "module": "audio.denoise" },
            { "module": "audio.duck", "params": { "under": ["b"] } },
            { "module": "audio.compressor", "params": { "ratio": 1 } },
            { "module": "audio.compressor", "bypass": true },
            { "module": "audio.eq", "params": { "midGainDb": 90, "highCutHz": 10 } },
        ]));
        let expected = [
            Stage::Denoise(Denoise {
                amount: 0.5,
                floor_db: -52.0,
            }),
            Filter::boost(FilterKind::Bell, 1000.0, 1.0, 24.0),
            Filter::cut(FilterKind::HighCut, 1000.0),
        ];
        assert_eq!(track_stages(&track, Some(-52.0)), expected);
    }

    #[test]
    fn a_filter_does_what_its_band_says() {
        let at = |stage: Stage, hz: f64| match stage {
            Stage::Filter(filter) => filter.response_db(48_000.0, hz),
            _ => panic!("no filter"),
        };
        let bell = Filter::boost(FilterKind::Bell, 1000.0, 2.0, 9.0);
        assert!((at(bell, 1000.0) - 9.0).abs() < 1e-9 && at(bell, 50.0).abs() < 0.05);
        let shelf = Filter::boost(FilterKind::HighShelf, 4000.0, 1.0, -12.0);
        assert!((at(shelf, 23_000.0) + 12.0).abs() < 0.05 && at(shelf, 100.0).abs() < 0.01);
        assert!((at(shelf, 4000.0) + 6.0).abs() < 1e-9);
        let cut = Filter::cut(FilterKind::LowCut, 100.0);
        assert!((at(cut, 100.0) + 3.01).abs() < 0.01 && (at(cut, 25.0) + 24.0).abs() < 0.1);
    }

    #[test]
    fn noise_is_read_from_the_pauses() {
        let mut levels = vec![-20.0; 85];
        levels.extend([-61.3; 15]);
        assert_eq!(noise_db(&Envelope::new(100.0, levels)), Some(-55.3));
        assert_eq!(noise_db(&Envelope::new(100.0, Vec::new())), None);
        assert_eq!(noise_db(&Envelope::new(100.0, vec![-3.0])), Some(-20.0));
    }
}
