//! Pictures of media that needn't be in the open project, for the window of this process.

use std::path::PathBuf;
use std::sync::Arc;

use tokio::runtime::Handle;

use crate::footage_search::FootageIndex;
use crate::recent_media::RecentMediaIndex;

#[derive(Clone)]
pub struct LibraryPictures {
    recent: Arc<RecentMediaIndex>,
    footage: Arc<FootageIndex>,
    runtime: Handle,
}

impl LibraryPictures {
    pub(crate) fn new(
        recent: Arc<RecentMediaIndex>,
        footage: Arc<FootageIndex>,
        runtime: Handle,
    ) -> Self {
        Self {
            recent,
            footage,
            runtime,
        }
    }

    /// Of a media of any project, by its id in `media.recent`.
    pub fn recent(&self, id: &str) -> Option<PathBuf> {
        self.recent.picture(id).filter(|picture| picture.exists())
    }

    /// Of a second of a clip that the search knows, as a JPEG. Blocks until it is drawn.
    pub fn moment(&self, fingerprint: &str, second: u32) -> Option<Vec<u8>> {
        self.runtime
            .block_on(self.footage.picture(fingerprint, second))
    }
}
