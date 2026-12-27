//! What plays in the viewer, single pictures of a project, and what an export needs to know. The
//! parts of a system come in through `Platform`.

mod drawings;
mod error;
mod export;
mod files;
#[cfg(feature = "test-support")]
pub mod finished;
mod grabber;
mod graphics;
mod host;
mod inspector;
mod letters;
mod library;
mod outlines;
mod pacer;
mod places;
mod plan;
mod platform;
mod player;
mod seen;
mod sketcher;
#[cfg(feature = "test-support")]
pub mod test_support;
mod treatments;

pub use error::EngineError;
pub use export::{
    ExportProgress, ExportReport, ExportSettings, ExportStep, Page, clean_up_after, encoder_for,
    export, find_loudness_gain, measure_size, shown_in_video, trace_mix, why_not_writable,
    would_replace_footage,
};
pub use grabber::Grabber;
pub use graphics::{Insert, Lists, Study};
pub use host::{Playhead, PlayheadTrack, ViewerView, WindowHost, WindowView};
pub use inspector::{Inspector, Reading, Wording};
pub use letters::{Letters, Stop};
pub use library::MediaLibrary;
pub use outlines::{Outline, Outlines};
pub use pacer::{Pacer, Tick, timer_pacer};
pub use places::Places;
pub use plan::{Late, Performance, Planned, Planner, Wanted};
pub use platform::{MakeImporter, MakeOutput, Platform};
pub use player::{Player, PlayerEvent, PlayerStats, Position, Program, Surface, TellPlayer, View};
pub use seen::Unseen;
pub use sketcher::Sketcher;
pub use uncut_scene::{NodeBox, has_names, is_font_file, read_font};
