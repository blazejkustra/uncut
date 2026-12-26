//! A frame of a project folder, decoded and composed.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use uncut_core::Timeline;
use uncut_engine::Planner;
use uncut_media::tools::Tools;
use uncut_media::{Decoders, Frame, MediaAddress, MediaError, MediaFile, MediaTime, pipe_decoders};
use uncut_model::{ItemType, Media, Project};
use uncut_render::{Compositor, FrameSet, Gpu, Picture, PlaneImporter, upload_importer};
use uncut_scene::Fonts;

use crate::cases::Case;

pub struct Artist {
    tools: Tools,
    /// The first that can read a file does.
    decoders: Vec<Arc<dyn Decoders>>,
    compositor: Compositor,
    planner: Planner,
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
        })
    }

    pub fn draw(&mut self, folder: &Path, case: &Case, size: (u32, u32)) -> Result<Drawn> {
        let text = std::fs::read_to_string(folder.join("project.json"))
            .with_context(|| folder.display().to_string())?;
        let project = Project::from_file_text(&text)?;
        let picture = self.compose(folder, project.clone(), case.frame, size)?;
        let ground = self.compose(folder, grounds_of(&project), case.frame, size)?;
        Ok(Drawn { picture, ground })
    }

    fn compose(
        &mut self,
        folder: &Path,
        project: Project,
        frame: f64,
        size: (u32, u32),
    ) -> Result<Picture> {
        let timeline = Timeline::new(&Arc::new(project));
        let markup = |media: &Media| {
            let text = std::fs::read_to_string(folder.join(&media.path)).ok()?;
            Some(Arc::from(text))
        };
        let planned = self.planner.plan(&timeline, frame, &markup);
        if let Some((item, problem)) = planned.problems.first() {
            bail!("{item}: {problem}");
        }
        let mut frames = FrameSet::default();
        for wanted in planned.pictures {
            let mut media = timeline.project().media.iter();
            let media = media
                .find(|media| media.id == wanted.media)
                .context("no media")?;
            let address = MediaAddress::File(folder.join(&media.path));
            let file = MediaFile::open(&address, &self.tools)?;
            let at = MediaTime::from_seconds(wanted.seconds);
            frames.0.push((wanted.layer, self.decode(&file, at)?));
        }
        Ok(self.compositor.read_back(&planned.plan, &frames, size)?)
    }

    fn decode(&self, file: &Arc<MediaFile>, at: MediaTime) -> Result<Arc<Frame>, MediaError> {
        let mut refused = MediaError::Unsupported("no decoder".to_owned());
        for decoders in &self.decoders {
            match decoders.picture(file, at, None) {
                Err(error @ MediaError::Unsupported(_)) => refused = error,
                decoded => return decoded,
            }
        }
        Err(refused)
    }
}

type Parts = (Vec<Arc<dyn Decoders>>, Box<dyn PlaneImporter>);

fn portable_parts(tools: &Tools) -> Parts {
    (vec![pipe_decoders(tools)], upload_importer())
}

#[cfg(target_os = "macos")]
fn native_parts(gpu: &Arc<Gpu>, tools: &Tools) -> Result<Parts> {
    Ok((
        vec![uncut_mac::decode::mac_decoders(), pipe_decoders(tools)],
        uncut_mac::import::native_importer(gpu)?,
    ))
}

#[cfg(not(target_os = "macos"))]
fn native_parts(_gpu: &Arc<Gpu>, _tools: &Tools) -> Result<Parts> {
    bail!("only a Mac has VideoToolbox")
}

/// The project with nothing but its colour grounds.
fn grounds_of(project: &Project) -> Project {
    let mut project = project.clone();
    for track in &mut project.tracks {
        Arc::make_mut(track)
            .items
            .retain(|item| item.item_type == ItemType::Component);
    }
    project
}
