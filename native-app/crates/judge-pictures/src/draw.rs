//! A frame of a project folder, decoded and composed.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use uncut_core::Timeline;
use uncut_core::component::SOLID;
use uncut_engine::Planner;
use uncut_media::tools::Tools;
use uncut_media::{Decoders, Frame, MediaAddress, MediaFile, MediaTime, first_able, pipe_decoders};
use uncut_model::{Id, Media, Project};
use uncut_render::{
    Compositor, Content, FramePlan, FrameSet, Gpu, LayerId, Picture, PlaneImporter, Slot,
    upload_importer,
};
use uncut_scene::{Fonts, PictureRef};

use crate::cases::Case;

const SKETCH: (u32, u32) = (480, 270);

/// Frames that were decoded, by their file and the bits of their time.
type Decoded = Rc<RefCell<HashMap<(PathBuf, u64), Arc<Frame>>>>;

pub struct Artist {
    tools: Tools,
    decoders: Arc<dyn Decoders>,
    pub compositor: Compositor,
    planner: Planner,
    /// Kept only when the same frames are drawn again and again.
    decoded: Option<Decoded>,
}

/// A frame of a project, ready to be composed.
pub struct Prepared {
    pub plan: FramePlan,
    /// The media it shows, and when.
    pub wanted: Vec<(LayerId, Id, f64)>,
}

pub fn project_in(folder: &Path) -> Result<Project> {
    let text = std::fs::read_to_string(folder.join("project.json"))
        .with_context(|| folder.display().to_string())?;
    Ok(Project::from_file_text(&text)?)
}

pub struct Drawn {
    pub picture: Picture,
    /// The same frame without its clips and texts.
    pub ground: Picture,
}

impl Artist {
    pub fn new(native: bool) -> Result<Self> {
        let tools = Tools::from_environment();
        let gpu = Gpu::new()?;
        let (decoders, importer) = if native {
            native_parts(&gpu, &tools)?
        } else {
            portable_parts(&tools)
        };
        Ok(Self {
            tools,
            decoders,
            compositor: Compositor::new(gpu, importer)?,
            planner: Planner::new(Fonts::load(&[])),
            decoded: None,
        })
    }

    /// Another one that has drawn nothing yet. Both remember the frames they decode.
    pub fn twin(&mut self, native: bool) -> Result<Self> {
        let decoded = self.decoded.get_or_insert_default();
        Ok(Self {
            decoded: Some(Rc::clone(decoded)),
            ..Self::new(native)?
        })
    }

    pub fn draw(&mut self, folder: &Path, case: &Case, size: (u32, u32)) -> Result<Drawn> {
        let project = project_in(folder)?;
        let picture = self.compose(folder, project.clone(), case.frame, size)?;
        let ground = self.compose(folder, grounds_of(&project), case.frame, size)?;
        Ok(Drawn { picture, ground })
    }

    /// Only the picture, in a few pixels.
    pub fn sketch(&mut self, folder: &Path, case: &Case) -> Result<Picture> {
        self.compose(folder, project_in(folder)?, case.frame, SKETCH)
    }

    fn compose(
        &mut self,
        folder: &Path,
        project: Project,
        frame: f64,
        size: (u32, u32),
    ) -> Result<Picture> {
        let timeline = Timeline::new(&Arc::new(project));
        let prepared = self.prepare(folder, &timeline, frame)?;
        let frames = self.frames_of(folder, timeline.project(), &prepared.wanted)?;
        Ok(self.compositor.read_back(&prepared.plan, &frames, size)?)
    }

    pub fn prepare(&mut self, folder: &Path, timeline: &Timeline, frame: f64) -> Result<Prepared> {
        let markup = |media: &Media| {
            let text = std::fs::read_to_string(folder.join(&media.path)).ok()?;
            Some(Arc::from(text))
        };
        let planned = self.planner.plan(timeline, frame, &markup);
        if let Some((item, problem)) = planned.problems.first() {
            bail!("{item}: {problem}");
        }
        let pictures = planned.pictures.into_iter();
        let mut wanted: Vec<_> = pictures
            .map(|picture| (picture.layer, picture.media, picture.seconds))
            .collect();
        wanted.extend(pictures_in_nodes(&planned.plan));
        Ok(Prepared {
            plan: planned.plan,
            wanted,
        })
    }

    pub fn frames_of(
        &self,
        folder: &Path,
        project: &Project,
        wanted: &[(LayerId, Id, f64)],
    ) -> Result<FrameSet> {
        let mut frames = FrameSet::default();
        for (layer, id, seconds) in wanted {
            let frame = self.decoded(folder, project, id, *seconds)?;
            frames.0.push((layer.clone(), frame));
        }
        Ok(frames)
    }

    fn decoded(
        &self,
        folder: &Path,
        project: &Project,
        id: &str,
        seconds: f64,
    ) -> Result<Arc<Frame>> {
        let mut media = project.media.iter();
        let media = media
            .find(|media| media.id == *id)
            .with_context(|| format!("no media {id}"))?;
        let path = folder.join(&media.path);
        let key = (path.clone(), seconds.to_bits());
        let known = self.decoded.as_ref();
        if let Some(frame) = known.and_then(|known| known.borrow().get(&key).cloned()) {
            return Ok(frame);
        }
        let file = MediaFile::open(&MediaAddress::File(path), &self.tools)?;
        let at = MediaTime::from_seconds(seconds);
        let frame = self.decoders.picture(&file, at, None)?;
        if let Some(known) = known {
            known.borrow_mut().insert(key, Arc::clone(&frame));
        }
        Ok(frame)
    }
}

/// The media that components show.
fn pictures_in_nodes(plan: &FramePlan) -> Vec<(LayerId, Id, f64)> {
    let mut found = Vec::new();
    for layer in &plan.layers {
        let Content::Nodes(samples) = &layer.content else {
            continue;
        };
        for (sample, list) in samples.iter().enumerate() {
            for (picture, wanted) in list.pictures.iter().enumerate() {
                let PictureRef::Media { id, seconds } = wanted else {
                    continue;
                };
                let slot = Slot::Node {
                    sample: sample as u16,
                    picture: picture as u16,
                };
                let layer = LayerId {
                    item: layer.item.clone(),
                    slot,
                };
                found.push((layer, id.clone(), *seconds));
            }
        }
    }
    found
}

type Parts = (Arc<dyn Decoders>, Box<dyn PlaneImporter>);

fn portable_parts(tools: &Tools) -> Parts {
    (pipe_decoders(tools), upload_importer())
}

#[cfg(target_os = "macos")]
fn native_parts(gpu: &Arc<Gpu>, tools: &Tools) -> Result<Parts> {
    Ok((
        first_able(vec![
            uncut_mac::decode::mac_decoders(),
            pipe_decoders(tools),
        ]),
        uncut_mac::import::native_importer(gpu)?,
    ))
}

#[cfg(not(target_os = "macos"))]
fn native_parts(_gpu: &Arc<Gpu>, _tools: &Tools) -> Result<Parts> {
    bail!("only a Mac has VideoToolbox")
}

/// The project with nothing but the colour grounds of its main track.
fn grounds_of(project: &Project) -> Project {
    let mut project = project.clone();
    for track in &mut project.tracks {
        let track = Arc::make_mut(track);
        let is_main = track.is_main();
        track
            .items
            .retain(|item| is_main && item.component.as_deref() == Some(SOLID));
    }
    project
}
