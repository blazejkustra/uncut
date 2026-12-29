//! What is said in the media of a project: where the words are heard on the timeline, and edits that
//! cut by them.

mod cut;
mod edges;
mod fillers;
mod heard;
mod pauses;
mod scope;
mod spans;
mod speech;
mod whole;

pub use cut::{CutText, CutWords, TextCut, TextCutRequest};
pub use edges::{HeardSpeech, SpeechSounds, silence_in, speech_edges};
pub(crate) use fillers::hesitations_in;
pub use fillers::{DISCOURSE, Filler, FillerKind, HESITATIONS, begins_after_fillers, fillers_of};
pub use heard::{HeardWord, Transcripts, words_in, words_on_main};
pub use pauses::{LEAST_PAUSE, Pause, PauseEdge, USUAL_PAUSE, head_frames, pauses_of, tail_frames};
pub use scope::TranscriptScope;
pub(crate) use spans::word_ids;
pub use speech::{Quiet, Speech, SpeechSegment, Stretch, Transcript};
pub use whole::{CaptionsAsked, HeardWords, SourceChoice, Transcribed, TranscriptCut};
