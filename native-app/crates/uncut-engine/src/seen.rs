//! What was seen in the footage of a clip, for the effects that need it.

use std::sync::Arc;

use uncut_core::Visual;
use uncut_core::clip_box::Rect;
use uncut_core::effects::ClipEffects;
use uncut_core::vision::{Need, seconds_seen};
use uncut_media::Matte;
use uncut_model::{Id, Project};

use crate::MediaLibrary;

/// An effect whose footage hasn't been looked at yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unseen {
    pub item: Id,
    pub needs: Need,
}

#[derive(Default)]
pub(crate) struct Seen {
    pub faces: Vec<Rect>,
    pub matte: Option<Arc<Matte>>,
    pub missing: Vec<Need>,
}

impl Seen {
    pub fn lacks_matte(&self) -> bool {
        self.missing.iter().any(|needs| *needs != Need::Faces)
    }

    pub fn of(
        library: &dyn MediaLibrary,
        visual: &Visual,
        project: &Project,
        effects: &ClipEffects,
    ) -> Self {
        let mut seen = Self::default();
        let Some(media) = &visual.item.media else {
            return seen;
        };
        let seconds = seconds_seen(project, &visual.item, visual.local);
        if let Some(cutout) = &effects.cutout {
            seen.matte = library.matte(media, cutout, seconds);
            if seen.matte.is_none() {
                seen.missing.push(cutout.needs());
            }
        }
        if let Some(blur) = &effects.face_blur {
            match library.faces(media, seconds) {
                Some(faces) => {
                    let is_picked = |id: &u32| blur.faces.is_empty() || blur.faces.contains(id);
                    let picked = faces.into_iter().filter(|(id, _)| is_picked(id));
                    seen.faces = picked.map(|(_, area)| area).collect();
                }
                None => seen.missing.push(Need::Faces),
            }
        }
        seen
    }
}
