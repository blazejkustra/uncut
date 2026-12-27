//! Posters, the frames along a video and peaks, from the files the service layer makes.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use image::{ImageFormat, RgbImage};
use uncut_core::Timeline;
use uncut_engine::Inspector;
use uncut_media::{Filmstrip, MediaAddress, MediaKind, Poster, StripLayout, find_poster};
use uncut_model::{Item, JsonField as _, Media, Project, Theme};
use uncut_script::FoundElements;
use uncut_ui::host::{Artwork, Found, Grab, Measure, Peaks, Pixels, ProjectCard};

use super::material::Material;
use super::{boxes, captions, stills, vector};

/// How much of the strips stays decoded. A strip is needed as a whole for its first frame, and its
/// other frames are asked for right after.
const MOST_STRIP_BYTES: usize = 24 << 20;

struct Strip {
    file: PathBuf,
    layout: StripLayout,
    frames: RgbImage,
}

pub struct Footages {
    material: Arc<dyn Material>,
    /// The last one used is last.
    strips: Mutex<Vec<Arc<Strip>>>,
}

impl Footages {
    pub fn new(material: Arc<dyn Material>) -> Self {
        Self {
            material,
            strips: Mutex::default(),
        }
    }

    fn strip(&self, found: Filmstrip) -> Option<Arc<Strip>> {
        let mut strips = self.strips.lock().unwrap_or_else(PoisonError::into_inner);
        let known = strips.iter().position(|it| it.file == found.picture);
        let strip = match known {
            Some(index) => strips.remove(index),
            None => Arc::new(Strip {
                frames: jpeg(&found.picture)?,
                file: found.picture,
                layout: found.layout,
            }),
        };
        strips.push(strip.clone());
        while strips.len() > 1 && bytes_of(&strips) > MOST_STRIP_BYTES {
            strips.remove(0);
        }
        Some(strip)
    }
}

fn bytes_of(strips: &[Arc<Strip>]) -> usize {
    strips.iter().map(|strip| strip.frames.as_raw().len()).sum()
}

impl Strip {
    fn frame(&self, seconds: f64) -> Pixels {
        let (x, y) = self.layout.tile_at(seconds);
        let (width, height) = (self.layout.tile_width, self.layout.tile_height);
        pixels(&image::imageops::crop_imm(&self.frames, x, y, width, height).to_image())
    }
}

fn pixels(picture: &RgbImage) -> Pixels {
    let bytes = picture.pixels().flat_map(|it| [it[0], it[1], it[2], 255]);
    Pixels {
        width: picture.width(),
        height: picture.height(),
        bytes: Arc::new(bytes.collect()),
    }
}

fn read(file: &Path) -> Option<Pixels> {
    Some(pixels(&jpeg(file)?))
}

fn jpeg(file: &Path) -> Option<RgbImage> {
    let bytes = std::fs::read(file).ok()?;
    let picture = image::load_from_memory_with_format(&bytes, ImageFormat::Jpeg).ok()?;
    Some(picture.into_rgb8())
}

impl Artwork for Footages {
    fn poster(&self, media: &str) -> Option<Pixels> {
        if let Some(MediaAddress::File(file)) = self.material.original(&media.into())
            && vector::is_svg(&file)
        {
            return vector::draw(&file);
        }
        read(&self.material.poster(media)?)
    }

    fn frame(&self, media: &str, seconds: f64, _: u32) -> Found {
        let strip = self.material.filmstrip(media).and_then(|it| self.strip(it));
        match strip {
            Some(strip) => Found::Here(strip.frame(seconds)),
            None => Found::Meanwhile(self.poster(media)),
        }
    }

    fn make_frames(&self, media: &str) -> bool {
        self.material.make_filmstrip(media).is_some()
    }

    fn peaks(&self, media: &str) -> Option<Peaks> {
        let peaks = self.material.peaks(media)?;
        Some(Peaks {
            per_second: peaks.per_second,
            values: Arc::new(peaks.values),
        })
    }

    fn recent(&self, id: &str) -> Option<Pixels> {
        read(&self.material.recent(id)?)
    }

    fn moment(&self, fingerprint: &str, second: u32) -> Option<Pixels> {
        let picture = self.material.moment(fingerprint, second)?;
        let picture = image::load_from_memory_with_format(&picture, ImageFormat::Jpeg).ok()?;
        Some(pixels(&picture.into_rgb8()))
    }

    fn elements(&self, project: &Arc<Project>, item: &Item) -> Result<FoundElements, String> {
        Inspector::new(Arc::clone(&self.material) as _).elements(project, item)
    }

    fn grab(&self) -> Option<Box<dyn Grab>> {
        stills::open(Arc::clone(&self.material) as _)
    }

    fn measure(&self) -> Option<Box<dyn Measure>> {
        boxes::open(Arc::clone(&self.material) as _)
    }

    fn project(&self, dir: &str, _: u32) -> Option<ProjectCard> {
        let folder = self.material.is_here().then_some(Path::new(dir))?;
        let text = std::fs::read(folder.join("project.json")).ok()?;
        let project = Project::from_value(serde_json::from_slice(&text).ok()?).ok()?;
        let project = Arc::new(project);
        let timeline = Timeline::new(&project);
        let first = first_picture(&project);
        Some(ProjectCard {
            seconds: timeline.layout().duration / project.canvas.fps,
            picture: first.and_then(|media| picture_in(folder, media)),
        })
    }

    fn caption_styles(&self, theme: Option<&Theme>) -> Vec<(&'static str, Pixels)> {
        captions::draw_styles(Arc::clone(&self.material) as _, theme)
    }
}

/// The media the project starts with.
fn first_picture(project: &Project) -> Option<&Media> {
    let main = project.tracks.iter().find(|track| track.is_main())?;
    let shown = main.items.iter().filter_map(|item| item.media.as_ref());
    let mut media = shown.filter_map(|id| project.media.iter().find(|media| media.id == *id));
    let picture = media.find(|media| media.kind != MediaKind::Audio);
    picture.map(Arc::as_ref)
}

fn picture_in(folder: &Path, media: &Media) -> Option<Pixels> {
    let path = folder.join(&media.path);
    if vector::is_svg(&path) {
        return vector::draw(&path);
    }
    let poster = find_poster(&Poster {
        project: folder,
        media_id: &media.id,
        path: &path,
        kind: media.kind,
        seconds: None,
    });
    read(&poster?)
}
