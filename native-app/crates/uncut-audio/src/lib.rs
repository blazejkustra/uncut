//! The sound of a project: the mix that the preview plays and the export writes, its limiter, the
//! clock that pictures follow, and what a sound device has to do.

mod clock;
mod device;
mod effects;
mod finished;
mod levels;
mod live;
mod loudness;
mod master;
mod mix;
mod pace;
mod playout;
mod priority;
mod silent;
mod sinc;
mod stretch;

pub use clock::{AudioClock, Heard, HostTime};
pub use device::{AudioDevice, AudioError, DeviceEvent};
pub use finished::FinishedMix;
pub use levels::{Level, Levels, Meters};
pub use live::{LiveMix, MakeDevice, SoundEvent};
pub use loudness::{
    KeptMix, Loudness, LoudnessError, LoudnessGain, LoudnessMeter, LoudnessTrace, MixBlocks,
    find_loudness_gain, loudness_gain,
};
pub use master::MasterChain;
pub use mix::{Missing, MixEngine, OpenSound};
pub use playout::{Cut, Feeder, Playout, playout};
pub use priority::keep_up_with_sound;
pub use silent::SilentDevice;

pub const RATE: u32 = 48_000;
/// 10 ms. Gains are read once per block and ramp to the next.
pub const BLOCK: usize = 480;
/// Left and right.
pub type Block = [[f32; 2]; BLOCK];
