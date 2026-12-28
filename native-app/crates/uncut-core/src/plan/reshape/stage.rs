use std::sync::Arc;

use uncut_model::{Item, Media, Op, Project};

use super::unlocked;
use crate::Layout;
use crate::clip_box::ClipBox;
use crate::plan::Desk;
use crate::plan::item_box::item_box;

/// A project with the time and the media of each item.
pub(super) struct Stage {
    pub project: Arc<Project>,
    pub clips: Vec<Clip>,
}

#[derive(Clone)]
pub(super) struct Clip {
    pub item: Arc<Item>,
    pub start: f64,
    pub duration: f64,
    pub media: Option<Arc<Media>>,
}

impl Clip {
    pub fn id(&self) -> &str {
        &self.item.id
    }

    pub fn end(&self) -> f64 {
        self.start + self.duration
    }
}

impl Stage {
    pub fn new(project: Arc<Project>) -> Self {
        let layout = Layout::new(&project.tracks);
        let media_of = |item: &Item| {
            let id = item.media.as_ref()?;
            project.media.iter().find(|media| media.id == *id).cloned()
        };
        let lanes = project.tracks.iter().enumerate();
        let clips = lanes.flat_map(|(lane, track)| {
            let items = track.items.iter().zip(layout.starts(lane));
            items.map(|(item, start)| Clip {
                item: Arc::clone(item),
                start: *start,
                duration: item.duration,
                media: media_of(item),
            })
        });
        Self {
            clips: clips.collect(),
            project,
        }
    }

    /// The project after these ops. None when there are none or they can't be made.
    pub fn after(&self, ops: &[Op]) -> Option<Arc<Project>> {
        let is_edit = !ops.is_empty();
        let desk = is_edit.then(|| Desk::new(Arc::clone(&self.project)))?;
        desk.draft(&unlocked(&self.project, ops.to_vec())).ok()
    }

    /// The box of a clip at one of its frames.
    pub fn box_at(&self, clip: &Clip, local: f64) -> ClipBox {
        let local = local.round().clamp(0.0, clip.duration - 1.0);
        item_box(
            &clip.item,
            clip.media.as_deref(),
            &self.project.canvas,
            local,
        )
    }

    /// The same without its keys.
    pub fn resting_box(&self, clip: &Clip) -> ClipBox {
        let mut item = (*clip.item).clone();
        item.keys = None;
        let still = Clip {
            item: Arc::new(item),
            ..clip.clone()
        };
        self.box_at(&still, 0.0)
    }
}
