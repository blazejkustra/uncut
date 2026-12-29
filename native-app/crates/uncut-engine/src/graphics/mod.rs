//! Graphics written as scripts. The player, single pictures and exports draw them through the same
//! `Performer`, and get the media inside drawings from the same `Inserts`.

mod inserts;
mod performer;
mod placeholder;

use std::sync::Arc;

use uncut_core::Visual;
use uncut_model::{Frame, Item, ItemType, Project};
use uncut_scene::{DrawList, Shutter};

pub use inserts::Insert;
pub(crate) use inserts::{InsertError, Inserts, wait_for};
pub(crate) use performer::Performer;
pub use performer::Study;
pub(crate) use placeholder::{ended, placeholder};

/// What a graphic shows in one picture: a drawing, or the sub-frames of motion blur.
pub type Lists = Vec<Arc<DrawList>>;

/// A graphic at a frame of its item, which may lie before its start or after its end while a
/// transition shows it.
#[derive(Clone, Debug)]
pub(crate) struct Cue {
    pub item: Arc<Item>,
    pub local: Frame,
}

impl Cue {
    pub fn of(visual: &Visual) -> Self {
        Self {
            item: Arc::clone(&visual.item),
            local: visual.local,
        }
    }
}

/// How a graphic is blurred by its own moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Blur {
    pub shutter: Shutter,
    /// The most sub-frames of a fast frame.
    pub most: u16,
}

/// Why a graphic isn't drawn.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub(crate) enum Trouble {
    #[error("{0}")]
    Unreadable(String),
    #[error("{message}")]
    Failed {
        message: String,
        /// It is one moment that can't be drawn, and not the script as a whole.
        has_loaded: bool,
    },
}

/// Whether the item is a graphic that a script draws, or would.
pub(crate) fn is_graphic(item: &Item) -> bool {
    item.item_type == ItemType::Graphic
}

/// Why a picture of a video can't be made, in the words of the TypeScript app.
pub(crate) fn sentence_of(project: &Project, cue: &Cue, trouble: &Trouble) -> String {
    let item = &cue.item;
    let name = item.name.as_ref().unwrap_or(&item.id);
    let source = item.src.as_deref().unwrap_or_default();
    let has_loaded = matches!(
        trouble,
        Trouble::Failed {
            has_loaded: true,
            ..
        }
    );
    let when = if has_loaded {
        let seconds = cue.local / project.canvas.fps;
        format!(" at {seconds:.2} s (its frame {})", cue.local)
    } else {
        String::new()
    };
    format!("The graphic \"{name}\" ({source}) couldn't be drawn{when}: {trouble}")
}
