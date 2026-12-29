//! The footage index: what is said in the media of every project, and what somebody wrote about
//! their pictures, in one place that can be searched.

mod indexer;
mod passages;
mod project;
mod schema;
mod store;

pub use indexer::{Asked, Hit, Indexer, SCAN_DELAY, Status, Surroundings, WaitsFor};
pub use passages::{Passage, TimedWord, matched_words, speech_passages, terms_of, words_of};
pub use project::{ProjectClip, ProjectFootage};
pub use store::{Counts, Moment, Note, Place, Source, Store, StoreResult};
