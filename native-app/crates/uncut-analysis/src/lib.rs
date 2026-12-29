//! What there is to know of a media file: how loud it is and where it's silent, where its shots
//! begin and how steady and sharp they are, its beats, and the words that are said in it.
//!
//! Everything heavy is done by ffmpeg and whisper.cpp in programs of their own.

pub mod agent_tools;
mod analyzer;
mod beats;
mod cache;
mod fft;
pub mod footage;
mod job;
mod levels;
mod loudness;
mod messages;
pub mod models;
mod queue;
pub mod same_sound;
pub mod scores;
mod speaking;
pub mod transcript;
mod video;
pub mod vision;

pub use analyzer::Analyzer;
pub use beats::{Bars, Drop, bars_of, find_beats};
pub use cache::{Cache, Fingerprint, cached_result};
pub use job::{AnalysisError, Job};
pub use levels::{cached_envelope, measured_envelope};
pub use loudness::{LEAST_SILENCE, SILENCE_DB, measure_loudness};
pub use queue::{
    AnalysisJob, JobPhase, Outcome, Queue, Requested, Stage, Surroundings, Target, TargetKind, Wish,
};
pub use speaking::Speaking;
pub use video::{find_shots, study_picture};
