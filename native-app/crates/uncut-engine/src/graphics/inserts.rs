//! The media inside drawings: the frames of videos and the pictures that scripts and components
//! show.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use uncut_media::{
    Cancel, Decoders, Frame, FrameSource, LaneOptions, MediaAddress, MediaError, MediaTime,
};
use uncut_model::{Id, MediaKind, Project};
use uncut_render::{FrameSet, LayerId, Slot};
use uncut_scene::{DrawList, PictureRef};

use crate::MediaLibrary;
use crate::files::Files;

const AHEAD: usize = 4;
/// Lanes that nobody asked for in so many pictures close.
const LANE_LINGERS: u64 = 30;
const MOST_STILLS: usize = 64;
const CANCEL_CHECK: Duration = Duration::from_millis(100);

/// A picture inside the drawing of a layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Insert {
    pub layer: LayerId,
    pub picture: PictureRef,
}

#[derive(Clone, Debug, thiserror::Error)]
#[error("{name:?} couldn't be read: {error}")]
pub(crate) struct InsertError {
    /// The item whose drawing shows it.
    pub item: Id,
    pub media: Option<Id>,
    /// Of the file or the media.
    pub name: String,
    pub error: MediaError,
}

/// Decodes them. Blocks.
pub(crate) struct Inserts {
    library: Arc<dyn MediaLibrary>,
    files: Arc<Files>,
    decoders: Arc<dyn Decoders>,
    /// The largest a frame of a video is decoded.
    most: Option<(u32, u32)>,
    limit: Duration,
    lanes: HashMap<Place, Lane>,
    stills: HashMap<MediaAddress, Still>,
    turn: u64,
}

/// An item, a media, and which of its uses in one drawing it is: each runs at a time of its own.
type Place = (Id, Id, usize);

struct Lane {
    source: Box<dyn FrameSource>,
    turn: u64,
}

struct Still {
    changed: Option<SystemTime>,
    frame: Arc<Frame>,
}

impl Insert {
    /// All that the drawings of an item show.
    pub fn of(item: &Id, lists: &[Arc<DrawList>]) -> Vec<Self> {
        let mut found = Vec::new();
        for (sample, list) in lists.iter().enumerate() {
            for (picture, wanted) in list.pictures.iter().enumerate() {
                let slot = Slot::Node {
                    sample: sample as u16,
                    picture: picture as u16,
                };
                let item = item.clone();
                found.push(Self {
                    layer: LayerId { item, slot },
                    picture: wanted.clone(),
                });
            }
        }
        found
    }

    fn sample(&self) -> u16 {
        match self.layer.slot {
            Slot::Node { sample, .. } => sample,
            Slot::Picture | Slot::Cutout => 0,
        }
    }
}

impl Inserts {
    pub fn new(
        library: Arc<dyn MediaLibrary>,
        files: Arc<Files>,
        decoders: Arc<dyn Decoders>,
        most: Option<(u32, u32)>,
        limit: Duration,
    ) -> Self {
        Self {
            library,
            files,
            decoders,
            most,
            limit,
            lanes: HashMap::new(),
            stills: HashMap::new(),
            turn: 0,
        }
    }

    /// Adds the frames of one picture of the video.
    pub fn fill(
        &mut self,
        project: &Project,
        wanted: &[Insert],
        frames: &mut FrameSet,
        cancel: &Cancel,
    ) -> Result<(), InsertError> {
        self.turn += 1;
        let mut uses: HashMap<(&Id, u16, &str), usize> = HashMap::new();
        for insert in wanted {
            let frame = match &insert.picture {
                PictureRef::File(name) => {
                    let failed = |error| failure(insert, None, name, error);
                    self.file(name).map_err(failed)?
                }
                PictureRef::Media { id, seconds } => {
                    let seen = uses.entry((&insert.layer.item, insert.sample(), id));
                    let seen = seen.or_default();
                    let place = (insert.layer.item.clone(), id.clone(), *seen);
                    *seen += 1;
                    let at = MediaTime::from_seconds(*seconds);
                    let frame = self.media(project, place, at, cancel);
                    frame.map_err(|error| failure(insert, Some(id), id, error))?
                }
            };
            frames.0.push((insert.layer.clone(), frame));
        }
        let turn = self.turn;
        self.lanes.retain(|_, lane| lane.turn + LANE_LINGERS > turn);
        Ok(())
    }

    /// Closes the decoders. What stands still is kept.
    pub fn rest(&mut self) {
        self.lanes.clear();
    }

    fn file(&mut self, name: &str) -> Result<Arc<Frame>, MediaError> {
        let path = self.library.file(name).ok_or_else(unknown)?;
        self.still(MediaAddress::File(path))
    }

    fn media(
        &mut self,
        project: &Project,
        place: Place,
        at: MediaTime,
        cancel: &Cancel,
    ) -> Result<Arc<Frame>, MediaError> {
        let mut known = project.media.iter();
        let kind = known.find(|media| media.id == place.1).map(|it| it.kind);
        let address = self.library.original(&place.1).ok_or_else(unknown)?;
        if kind == Some(MediaKind::Image) {
            return self.still(address);
        }
        if !self.lanes.contains_key(&place) {
            let lane = self.open(&address, at)?;
            self.lanes.insert(place.clone(), lane);
        }
        let lane = self.lanes.get_mut(&place).ok_or_else(unknown)?;
        lane.turn = self.turn;
        let frame = wait_for(lane.source.as_ref(), at, self.limit, cancel);
        if frame.is_err() {
            self.lanes.remove(&place);
            self.files.forget(&address);
        }
        frame
    }

    fn open(&self, address: &MediaAddress, at: MediaTime) -> Result<Lane, MediaError> {
        let file = self.files.open(address)?;
        let options = LaneOptions {
            first: at,
            ahead: AHEAD,
            size: self.most,
            wake: None,
        };
        Ok(Lane {
            source: self.decoders.open(&file, options)?,
            turn: self.turn,
        })
    }

    fn still(&mut self, address: MediaAddress) -> Result<Arc<Frame>, MediaError> {
        let changed = match &address {
            MediaAddress::File(path) => std::fs::metadata(path)?.modified().ok(),
            _ => None,
        };
        if let Some(known) = self.stills.get(&address) {
            if known.changed == changed {
                return Ok(Arc::clone(&known.frame));
            }
            self.files.forget(&address);
        }
        let file = self.files.open(&address)?;
        let frame = self.decoders.picture(&file, MediaTime::ZERO, None)?;
        if self.stills.len() >= MOST_STILLS {
            self.stills.clear();
        }
        let still = Still {
            changed,
            frame: Arc::clone(&frame),
        };
        self.stills.insert(address, still);
        Ok(frame)
    }
}

/// In short waits, so that a cancel is heard.
pub(crate) fn wait_for(
    source: &dyn FrameSource,
    at: MediaTime,
    limit: Duration,
    cancel: &Cancel,
) -> Result<Arc<Frame>, MediaError> {
    let start = Instant::now();
    loop {
        if cancel.is_cancelled() {
            return Err(MediaError::Cancelled);
        }
        match source.wait(at, CANCEL_CHECK) {
            Err(MediaError::Stalled(_)) if start.elapsed() < limit => {}
            decided => return decided,
        }
    }
}

fn failure(insert: &Insert, media: Option<&Id>, name: &str, error: MediaError) -> InsertError {
    InsertError {
        item: insert.layer.item.clone(),
        media: media.cloned(),
        name: name.to_owned(),
        error,
    }
}

fn unknown() -> MediaError {
    MediaError::NotFound("its file isn't known".into())
}
