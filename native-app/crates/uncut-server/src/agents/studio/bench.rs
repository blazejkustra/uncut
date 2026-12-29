use std::path::PathBuf;
use std::sync::Arc;

use uncut_agent::hosts::Edit;
use uncut_core::Timeline;
use uncut_engine::{EngineError, Grabber, Inspector, MediaLibrary, Platform, Sketcher};
use uncut_media::Cancel;
use uncut_media::tools::Tools;
use uncut_model::Media;
use uncut_render::Picture;

use crate::exports::platform_with;
use crate::library::ProjectFiles;

/// What the studio's thread draws with. It is made when something needs it and kept between jobs.
pub struct Bench {
    pub tools: Tools,
    platform: Option<Platform>,
    sketcher: Option<Sketcher>,
    open: Option<Open>,
}

/// The project drawn last.
struct Open {
    folder: PathBuf,
    media: Vec<Arc<Media>>,
    fonts: Vec<PathBuf>,
    files: Arc<ProjectFiles>,
    grabber: Option<Grabber>,
    inspector: Option<Inspector>,
}

impl Bench {
    pub fn new(tools: Tools) -> Self {
        Self {
            tools,
            platform: None,
            sketcher: None,
            open: None,
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.tools.clone());
    }

    pub fn sketcher(&mut self) -> Result<&mut Sketcher, String> {
        let sketcher = match self.sketcher.take() {
            Some(sketcher) => sketcher,
            None => Sketcher::new(self.platform()?).map_err(|error| no_gpu(&error))?,
        };
        Ok(self.sketcher.insert(sketcher))
    }

    /// Single pictures as an export of that edit draws them.
    pub fn grabber(&mut self, edit: &Edit) -> Result<&mut Grabber, String> {
        let platform = self.platform()?;
        let open = self.open(edit);
        let grabber = match open.grabber.take() {
            Some(grabber) => grabber,
            None => {
                let files = Arc::clone(&open.files);
                Grabber::new(platform, files).map_err(|error| no_gpu(&error))?
            }
        };
        Ok(open.grabber.insert(grabber))
    }

    /// The scripts of that edit. It needs no GPU.
    pub fn inspector(&mut self, edit: &Edit) -> &mut Inspector {
        let open = self.open(edit);
        let files = &open.files;
        let inspector = || Inspector::new(Arc::clone(files) as _);
        open.inspector.get_or_insert_with(inspector)
    }

    pub fn grab(
        &mut self,
        edit: &Edit,
        timeline: &Arc<Timeline>,
        frame: f64,
        size: (u32, u32),
    ) -> Result<Picture, String> {
        let drawn = self.grabber(edit)?.grab(timeline, frame, size);
        drawn.map_err(|error| sentence(&error, edit))
    }

    /// The same with the motion blur of the export.
    pub fn grab_blurred(
        &mut self,
        edit: &Edit,
        timeline: &Arc<Timeline>,
        frame: f64,
        size: (u32, u32),
    ) -> Result<Picture, String> {
        let drawn = self.grabber(edit)?.grab_blurred(timeline, frame, size);
        drawn.map_err(|error| sentence(&error, edit))
    }

    fn platform(&mut self) -> Result<Platform, String> {
        if let Some(platform) = &self.platform {
            return Ok(platform.clone());
        }
        let platform = platform_with(self.tools.clone()).map_err(|error| no_gpu(&error))?;
        self.platform = Some(platform.clone());
        Ok(platform)
    }

    fn open(&mut self, edit: &Edit) -> &mut Open {
        let Edit {
            folder, project, ..
        } = edit;
        let files = ProjectFiles::new(folder, project);
        let fonts = files.brand_fonts();
        let open = self.open.take().filter(|open| {
            open.folder == *folder && open.media == project.media && open.fonts == fonts
        });
        let open = open.unwrap_or_else(|| Open {
            folder: folder.clone(),
            media: project.media.clone(),
            fonts,
            files: Arc::new(files.measuring(self.tools.clone(), Cancel::default())),
            grabber: None,
            inspector: None,
        });
        self.open.insert(open)
    }
}

fn no_gpu(error: &EngineError) -> String {
    format!("the renderer can't start here: {error}")
}

/// Why a picture couldn't be drawn, with the names that the agent knows.
pub(super) fn sentence(error: &EngineError, edit: &Edit) -> String {
    let EngineError::Media {
        media: Some(id),
        error,
    } = error
    else {
        return error.to_string();
    };
    let media = edit.project.media.iter().find(|media| media.id == *id);
    let name = media.map_or(id.as_str(), |media| &media.name);
    format!("{name} ({id}) couldn't be read: {error}")
}
