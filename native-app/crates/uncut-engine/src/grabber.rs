//! Single pictures of a project.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use uncut_core::Timeline;
use uncut_media::{
    Decoders, Frame, FrameSource, LaneOptions, MediaAddress, MediaError, MediaTime, first_able,
};
use uncut_model::{Id, Media, Project};
use uncut_render::{Compositor, FrameSet, Picture};
use uncut_scene::Fonts;

use crate::drawings::Drawings;
use crate::files::Files;
use crate::player::cast::{Part, on_screen};
use crate::{EngineError, MediaLibrary, Planner, Platform};

const DECODE_LIMIT: Duration = Duration::from_secs(20);
/// Lanes that stay open between calls.
const MOST_LANES: usize = 6;
/// A lane that is waited for counts as one on screen, so that it gets a decoder while others play.
const AHEAD_IN_USE: usize = 3;

/// Single pictures at full quality, from originals: stills, contact sheets, the critic, thumbnails.
/// One per thread. Keeps its lanes open between calls.
pub struct Grabber {
    library: Arc<dyn MediaLibrary>,
    files: Arc<Files>,
    decoders: Arc<dyn Decoders>,
    compositor: Compositor,
    planner: Option<(Vec<PathBuf>, Planner)>,
    drawings: Drawings,
    project: Option<Arc<Project>>,
    /// The one used last comes last.
    lanes: Vec<Open>,
}

struct Open {
    address: MediaAddress,
    source: Box<dyn FrameSource>,
}

impl Grabber {
    pub fn new(platform: Platform, library: Arc<dyn MediaLibrary>) -> Result<Self, EngineError> {
        let importer = (platform.importer)()?;
        Ok(Self {
            library,
            files: Files::new(platform.tools),
            decoders: first_able(platform.decoders),
            compositor: Compositor::new(platform.gpu, importer)?,
            planner: None,
            drawings: Drawings::default(),
            project: None,
            lanes: Vec::new(),
        })
    }

    /// Blocks.
    pub fn grab(
        &mut self,
        timeline: &Arc<Timeline>,
        frame: f64,
        size: (u32, u32),
    ) -> Result<Picture, EngineError> {
        self.open_project(timeline.project());
        let texts = self.drawings.by_media();
        let markup = |media: &Media| texts.get(&media.id).cloned();
        let planned = self.planner().plan(timeline, frame, &markup);
        if let Some((item, error)) = planned.problems.first() {
            return Err(EngineError::Graphic {
                item: item.clone(),
                message: error.to_string(),
            });
        }
        let parts = on_screen(timeline, frame);
        let mut frames = FrameSet::default();
        let mut used = Vec::new();
        for picture in planned.pictures {
            let part = parts.iter().find(|part| part.item == picture.layer.item);
            let Some(address) = part.map(|part| self.address(part)).transpose()?.flatten() else {
                continue;
            };
            let at = MediaTime::from_seconds(picture.seconds);
            let frame = self.decode(address, at, &mut used).map_err(|error| {
                let media = Some(picture.media.clone());
                EngineError::Media { media, error }
            })?;
            frames.0.push((picture.layer, frame));
        }
        self.keep(used);
        Ok(self.compositor.read_back(&planned.plan, &frames, size)?)
    }

    fn open_project(&mut self, project: &Arc<Project>) {
        let is_open = self
            .project
            .as_ref()
            .is_some_and(|known| Arc::ptr_eq(known, project));
        if !is_open {
            self.drawings.read(&project.media, self.library.as_ref());
            self.project = Some(Arc::clone(project));
        }
    }

    fn planner(&mut self) -> &mut Planner {
        let brand = self.library.brand_fonts();
        let known = self.planner.take().filter(|(paths, _)| *paths == brand);
        let planner = known.unwrap_or_else(|| {
            let planner = Planner::new(Fonts::load(&brand));
            (brand, planner)
        });
        &mut self.planner.insert(planner).1
    }

    /// `None` for a backwards copy that isn't there.
    fn address(&self, part: &Part) -> Result<Option<MediaAddress>, EngineError> {
        if let Some(reversed) = part.reversed {
            return Ok(self.library.reversed(&part.media, reversed));
        }
        let address = self.library.original(&part.media);
        address.map(Some).ok_or_else(|| unknown(&part.media))
    }

    fn decode(
        &mut self,
        address: MediaAddress,
        at: MediaTime,
        used: &mut Vec<Open>,
    ) -> Result<Arc<Frame>, MediaError> {
        let known = self.lanes.iter().position(|open| open.address == address);
        let open = match known {
            Some(index) => self.lanes.remove(index),
            None => self.open(address, at)?,
        };
        open.source.set_ahead(AHEAD_IN_USE);
        let frame = open.source.wait(at, DECODE_LIMIT);
        open.source.set_ahead(1);
        match &frame {
            Ok(_) => used.push(open),
            Err(_) => self.files.forget(&open.address),
        }
        frame
    }

    fn open(&self, address: MediaAddress, at: MediaTime) -> Result<Open, MediaError> {
        let file = self.files.open(&address)?;
        let options = LaneOptions {
            first: at,
            ahead: AHEAD_IN_USE,
            size: None,
            wake: None,
        };
        let source = self.decoders.open(&file, options)?;
        Ok(Open { address, source })
    }

    fn keep(&mut self, used: Vec<Open>) {
        self.lanes.extend(used);
        let extra = self.lanes.len().saturating_sub(MOST_LANES);
        self.lanes.drain(..extra);
    }
}

fn unknown(media: &Id) -> EngineError {
    EngineError::Media {
        media: Some(media.clone()),
        error: MediaError::NotFound("its file isn't known".into()),
    }
}
