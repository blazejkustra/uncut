use std::sync::Arc;

use uncut_model::{GainKey, Item, Master, Mixer, ModuleUse, Project, Track};

use crate::mix::Sound;

/// Ways a mix could be wrong. They stand for mistakes in the engine and are made around it, in what
/// it is given or in what comes out. `judge/ts/rust-faults.ts` makes them in its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Louder,
    RoundFades,
    NarrowPan,
    OneBlockLate,
    NoLimiter,
    SidesSwapped,
    LeftOnly,
    SmallerDuck,
    KeysIgnored,
}

const FAULT_DB: f64 = 0.75;
const BLOCK: usize = 480;

impl Fault {
    pub const ALL: [Self; 9] = [
        Self::Louder,
        Self::RoundFades,
        Self::NarrowPan,
        Self::OneBlockLate,
        Self::NoLimiter,
        Self::SidesSwapped,
        Self::LeftOnly,
        Self::SmallerDuck,
        Self::KeysIgnored,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Louder => "0.75 dB louder",
            Self::RoundFades => "fades of equal power",
            Self::NarrowPan => "pan too narrow",
            Self::OneBlockLate => "one block late",
            Self::NoLimiter => "no limiter",
            Self::SidesSwapped => "sides swapped",
            Self::LeftOnly => "left on both sides",
            Self::SmallerDuck => "ducks by 10 for 12 dB",
            Self::KeysIgnored => "volume keys ignored",
        }
    }

    pub fn spoil_project(self, project: &mut Project) {
        match self {
            Self::RoundFades => each_item(project, round_fades),
            Self::KeysIgnored => each_item(project, |item| item.gain_keys = None),
            Self::NarrowPan => each_mixer(project, |mixer| {
                mixer.pan = mixer.pan.map(|pan| pan * 0.8);
            }),
            Self::SmallerDuck => each_mixer(project, |mixer| {
                mixer.effects.iter_mut().flatten().for_each(duck_less);
            }),
            Self::NoLimiter => {
                let master = project.master.get_or_insert_with(Master::new);
                let mut off = ModuleUse::new("audio.limiter".to_owned());
                off.bypass = Some(true);
                master.effects = Some(vec![off]);
            }
            _ => {}
        }
    }

    pub fn spoil_sound(self, sound: &mut Sound) {
        match self {
            Self::Louder => {
                let gain = 10_f64.powf(FAULT_DB / 20.0) as f32;
                for sample in sound.iter_mut() {
                    *sample = sample.map(|side| side * gain);
                }
            }
            Self::OneBlockLate => {
                sound.truncate(sound.len() - BLOCK);
                sound.splice(..0, [[0.0; 2]; BLOCK]);
            }
            Self::SidesSwapped => sound.iter_mut().for_each(|sample| sample.reverse()),
            Self::LeftOnly => {
                for sample in sound.iter_mut() {
                    sample[1] = sample[0];
                }
            }
            _ => {}
        }
    }
}

fn each_track(project: &mut Project, change: impl Fn(&mut Track)) {
    for track in &mut project.tracks {
        change(Arc::make_mut(track));
    }
}

fn each_item(project: &mut Project, change: impl Fn(&mut Item)) {
    each_track(project, |track| {
        for item in &mut track.items {
            change(Arc::make_mut(item));
        }
    });
}

fn each_mixer(project: &mut Project, change: impl Fn(&mut Mixer)) {
    each_track(project, |track| {
        if let Some(mixer) = &mut track.mixer {
            change(mixer);
        }
    });
}

fn duck_less(effect: &mut ModuleUse) {
    if effect.module == "audio.duck"
        && let Some(params) = &mut effect.params
    {
        params.insert("amountDb".to_owned(), (-10).into());
    }
}

/// The fades as volume keys along a quarter of a sine.
fn round_fades(item: &mut Item) {
    let level = |share: f64| {
        let gain = (share * std::f64::consts::FRAC_PI_2).sin();
        (20.0 * gain.log10()).max(-60.0)
    };
    let keys = item.gain_keys.get_or_insert_default();
    let steps =
        |length: f64| (0..=length as usize).map(move |frame| (frame as f64, frame as f64 / length));
    if let Some(length) = item.fade_in.take() {
        keys.extend(steps(length).map(|(frame, share)| GainKey::new(frame, level(share))));
    }
    if let Some(length) = item.fade_out.take() {
        let start = item.duration - length;
        keys.extend(
            steps(length).map(|(frame, share)| GainKey::new(start + frame, level(1.0 - share))),
        );
    }
}
