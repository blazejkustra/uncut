//! Drawn scenes in place of footage, and made-up loudness.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{Options, Resolvers, Tree};
use uncut_model::{Item, Project, Theme};
use uncut_script::FoundElements;
use uncut_ui::host::{Artwork, Found, Grab, Measure, Peaks, Pixels, ProjectCard};

use super::sample;

const SCENES: [(&str, &str); 8] = [
    ("coast-road", include_str!("scenes/coast-road.svg")),
    ("sun-bay", include_str!("scenes/sun-bay.svg")),
    ("shoreline", include_str!("scenes/shoreline.svg")),
    ("lighthouse", include_str!("scenes/lighthouse.svg")),
    ("sunset", include_str!("scenes/sunset.svg")),
    ("blue-hour", include_str!("scenes/blue-hour.svg")),
    ("talk", include_str!("scenes/talk.svg")),
    ("road-second", include_str!("scenes/road-second.svg")),
];

/// The height of the picture that stands for a media.
const POSTER: u32 = 180;
const PEAKS_PER_SECOND: f64 = 60.0;

type Drawn = HashMap<(&'static str, u32), Pixels>;

#[derive(Default)]
pub struct Drawings {
    drawn: Mutex<Drawn>,
}

impl Drawings {
    pub fn scene(&self, media: &str, height: u32) -> Option<Pixels> {
        let (name, source) = SCENES.iter().find(|(name, _)| *name == media)?;
        let key = (*name, height);
        if let Some(pixels) = self.drawn.lock().ok()?.get(&key) {
            return Some(pixels.clone());
        }
        let pixels = draw(source, height)?;
        self.drawn.lock().ok()?.insert(key, pixels.clone());
        Some(pixels)
    }
}

fn draw(source: &str, height: u32) -> Option<Pixels> {
    let tree = Tree::from_str(source, &Options::default(), &Resolvers::default()).ok()?;
    let size = tree.size();
    let tall = height as f32 / size.height();
    let width = (size.width() * tall).round() as u32;
    let mut picture = Pixmap::new(width, height)?;
    let to_the_edge = Transform::from_scale(width as f32 / size.width(), tall);
    resvg::render(&tree, to_the_edge, &mut picture.as_mut());
    Some(Pixels {
        width,
        height,
        bytes: Arc::new(picture.take()),
    })
}

impl Artwork for Drawings {
    fn poster(&self, media: &str) -> Option<Pixels> {
        self.scene(media, POSTER)
    }

    fn frame(&self, media: &str, _: f64, height: u32) -> Found {
        self.scene(media, height)
            .map_or(Found::Missing, Found::Here)
    }

    /// They are all there.
    fn make_frames(&self, _: &str) -> bool {
        false
    }

    fn peaks(&self, media: &str) -> Option<Peaks> {
        let seconds = sample::seconds_of(media)?;
        let count = (seconds * PEAKS_PER_SECOND) as usize;
        let values = (0..count).map(|index| {
            let level = level_at(media, index as f64 / PEAKS_PER_SECOND);
            (level * 255.0) as u8
        });
        Some(Peaks {
            per_second: PEAKS_PER_SECOND,
            values: Arc::new(values.collect()),
        })
    }

    fn recent(&self, id: &str) -> Option<Pixels> {
        self.scene(id, POSTER)
    }

    fn moment(&self, fingerprint: &str, _: u32) -> Option<Pixels> {
        self.scene(fingerprint, POSTER)
    }

    fn elements(&self, _: &Arc<Project>, _: &Item) -> Result<FoundElements, String> {
        Err("The sample has no scripts.".to_string())
    }

    fn grab(&self) -> Option<Box<dyn Grab>> {
        None
    }

    fn measure(&self) -> Option<Box<dyn Measure>> {
        None
    }

    fn project(&self, dir: &str, height: u32) -> Option<ProjectCard> {
        let (seconds, scene) = sample::card(dir)?;
        Some(ProjectCard {
            seconds,
            picture: self.scene(scene, height),
        })
    }

    /// Only the renderer draws them.
    fn caption_styles(&self, _: Option<&Theme>) -> Vec<(&'static str, Pixels)> {
        Vec::new()
    }
}

/// How loud a media is at a second of it, 0 to 1.
pub fn level_at(media: &str, second: f64) -> f64 {
    let seed = media.bytes().map(u64::from).sum::<u64>();
    let index = (second * PEAKS_PER_SECOND) as u64;
    let at = second + seed as f64;
    let level = match media {
        "evening-theme" => music(at),
        _ => speech(at),
    };
    level * (0.75 + 0.25 * noise(index + seed * 977))
}

/// Sentences with pauses between them.
fn speech(at: f64) -> f64 {
    let sentence = ((at * 1.9).sin() + (at * 0.77).sin() * 0.7).max(0.0) / 1.7;
    let syllable = 0.6 + 0.4 * (at * 21.0).sin().abs();
    0.05 + 0.95 * sentence.powf(0.6) * syllable
}

fn music(at: f64) -> f64 {
    0.62 + 0.2 * (at * 0.9).sin() + 0.16 * (at * 6.3).sin().abs()
}

/// Between 0 and 1, the same for the same number.
fn noise(of: u64) -> f64 {
    let mixed = (of ^ (of >> 7)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((mixed >> 40) & 0xffff) as f64 / 65535.0
}
