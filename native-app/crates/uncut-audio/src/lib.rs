//! The sound of a project: the mix that the preview plays and the export writes, its limiter, the
//! clock that pictures follow, and what a sound device has to do.

mod clock;
mod device;
mod loudness;
mod master;
mod mix;
mod playout;

pub use clock::{AudioClock, Heard, HostTime};
pub use device::{AudioDevice, AudioError, DeviceEvent};
pub use loudness::{LoudnessGain, MixBlocks};
pub use master::{MasterChain, Meters};
pub use mix::{MixEngine, OpenSound};
pub use playout::{Cut, Feeder, Playout, playout};

pub const RATE: u32 = 48_000;
/// 10 ms. Gains are read once per block and ramp to the next.
pub const BLOCK: usize = 480;
/// Left and right.
pub type Block = [[f32; 2]; BLOCK];
