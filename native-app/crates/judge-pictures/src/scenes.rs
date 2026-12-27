//! Graphics written as scripts. No other app draws them, so their pictures are compared with ones
//! that a person looked at, drawn in another order, and drawn at the size of an export.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{Context, Result, bail};
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_render::{
    Compositor, Content, FramePlan, FrameSet, Gpu, Layer, Picture, upload_importer,
};
use uncut_scene::{Fonts, Resolver};
use uncut_script::{Folder, Graphic, Patience, Script, SharedResolver, Surroundings};

use crate::compare::{Area, Likeness, compare};
use crate::sheet;
use crate::tolerance::Tolerances;

const EXPORT: (u32, u32) = (1920, 1080);
/// Of the committed pictures, about what the preview draws.
const PREVIEW: (u32, u32) = (640, 360);
const SHRINK: usize = 3;
pub const FPS: f64 = 30.0;
const BLACK: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
const APPROVED: &str = "scene";
const SHRUNK: &str = "scene-size";

pub struct Scene {
    pub name: String,
    pub duration: f64,
    moments: Vec<f64>,
}

/// Lines of a name, a length and moments in seconds. A `#` starts a note.
pub fn read(path: &Path) -> Result<Vec<Scene>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let lines = text
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines
        .map(|line| scene(line).with_context(|| line.to_owned()))
        .collect()
}

fn scene(line: &str) -> Result<Scene> {
    let fields: Vec<_> = line.split('\t').collect();
    let [name, duration, moments] = fields[..] else {
        bail!("a name, a length and moments, with tabs between");
    };
    let moments: Result<Vec<f64>, _> = moments.split(',').map(str::parse).collect();
    Ok(Scene {
        name: name.to_owned(),
        duration: duration.parse()?,
        moments: moments?,
    })
}

pub struct Stage {
    folder: PathBuf,
    resolver: SharedResolver,
    pub compositor: Compositor,
}

/// A moment that isn't as it should be.
pub struct Fault {
    pub moment: String,
    pub what: String,
}

pub struct Verdict {
    pub worst: Likeness,
    /// The preview against the export made as small.
    pub worst_size: Likeness,
    pub faults: Vec<Fault>,
}

impl Stage {
    pub fn new(folder: PathBuf) -> Result<Self> {
        Ok(Self {
            folder,
            resolver: Rc::new(RefCell::new(Resolver::new(Fonts::load(&[])))),
            compositor: Compositor::new(Gpu::new()?, upload_importer())?,
        })
    }

    pub fn load(&self, scene: &Scene) -> Result<Script> {
        let graphic = Graphic {
            file: format!("{}.js", scene.name),
            width: EXPORT.0,
            height: EXPORT.1,
            fps: FPS,
            duration: scene.duration,
            props: "{}".to_owned(),
        };
        let around = Surroundings {
            folder: Folder::new(self.folder.clone()),
            media: Rc::new(BTreeSet::new()),
            components: None,
        };
        let script = Script::load(graphic, around, Rc::clone(&self.resolver), Patience::Export);
        Ok(script?)
    }

    pub fn draw(&mut self, script: &mut Script, seconds: f64, size: (u32, u32)) -> Result<Picture> {
        let plan = Self::plan(script, seconds)?;
        let frames = FrameSet::default();
        Ok(self.compositor.read_back(&plan, &frames, size)?)
    }

    pub fn plan(script: &mut Script, seconds: f64) -> Result<FramePlan> {
        let list = script.draw(seconds)?;
        let layer = Layer {
            item: "graphic".to_owned(),
            content: Content::Nodes([list].into_iter().collect()),
            clip_box: None,
            resting_area: None,
            opacity: 1.0,
            motion: Motion::default(),
            cut: TransitionEffect::default(),
            effects: None,
            faces: Vec::new(),
            matte: None,
            shaders: Vec::new(),
            local: seconds * FPS,
            seconds,
        };
        Ok(FramePlan {
            canvas: EXPORT,
            background: BLACK,
            layers: vec![layer],
        })
    }

    /// Writes the pictures that later runs are compared with.
    pub fn approve(&mut self, scene: &Scene) -> Result<()> {
        let mut script = self.load(scene)?;
        for seconds in &scene.moments {
            let picture = self.draw(&mut script, *seconds, PREVIEW)?;
            sheet::write(&picture, &self.picture_of(scene, *seconds))?;
        }
        Ok(())
    }

    pub fn judge(
        &mut self,
        scene: &Scene,
        tolerances: &Tolerances,
        out: Option<&Path>,
    ) -> Result<Verdict> {
        let (approved, shrunk) = (tolerances.of(APPROVED)?, tolerances.of(SHRUNK)?);
        let mut faults = Vec::new();
        let (mut likenesses, mut sizes) = (Vec::new(), Vec::new());
        let mut forwards = self.load(scene)?;
        let mut drawn = Vec::new();
        for seconds in &scene.moments {
            let picture = self.draw(&mut forwards, *seconds, PREVIEW)?;
            let expected = sheet::read(&self.picture_of(scene, *seconds))?;
            let likeness = compare(&expected, &picture, &black(PREVIEW));
            let large = self.draw(&mut forwards, *seconds, EXPORT)?;
            let from_large = compare(&smaller(&large), &picture, &black(PREVIEW));
            let mut fault = |what: String| {
                faults.push(Fault {
                    moment: format!("{seconds} s"),
                    what,
                });
            };
            for what in approved.faults(&likeness) {
                fault(what);
            }
            for what in shrunk.faults(&from_large) {
                fault(format!("export and preview differ, {what}, {from_large}"));
            }
            if let Some(out) = out {
                let sheet = sheet::side_by_side(&expected, &picture, Area::whole(PREVIEW));
                sheet::write(&sheet, &out.join(file_name(scene, *seconds)))?;
                sheet::write(&large, &out.join("large").join(file_name(scene, *seconds)))?;
            }
            likenesses.push(likeness);
            sizes.push(from_large);
            drawn.push((*seconds, picture));
        }
        let mut backwards = self.load(scene)?;
        for (seconds, picture) in drawn.iter().rev() {
            self.draw(&mut backwards, scene.duration - seconds, PREVIEW)?;
            if self.draw(&mut backwards, *seconds, PREVIEW)?.rgba != picture.rgba {
                faults.push(Fault {
                    moment: format!("{seconds} s"),
                    what: "another picture when drawn in another order".to_owned(),
                });
            }
        }
        Ok(Verdict {
            worst: worst_of(likenesses).context("no moments")?,
            worst_size: worst_of(sizes).context("no moments")?,
            faults,
        })
    }

    fn picture_of(&self, scene: &Scene, seconds: f64) -> PathBuf {
        self.folder.join(file_name(scene, seconds))
    }
}

/// The least similarity and the largest differences of all.
fn worst_of(all: Vec<Likeness>) -> Option<Likeness> {
    all.into_iter().reduce(|one, other| Likeness {
        similarity: one.similarity.min(other.similarity),
        colour: one.colour.max(other.colour),
        edge: one.edge.max(other.edge),
        ..one
    })
}

fn file_name(scene: &Scene, seconds: f64) -> String {
    format!("{}-{seconds}.png", scene.name)
}

fn black(size: (u32, u32)) -> Picture {
    let pixels = size.0 as usize * size.1 as usize;
    Picture {
        size,
        rgba: [0, 0, 0, 255].repeat(pixels),
    }
}

/// An export's picture at the size of the preview's, every pixel the mean of those it covers.
fn smaller(large: &Picture) -> Picture {
    let (width, height) = (PREVIEW.0 as usize, PREVIEW.1 as usize);
    let across = large.size.0 as usize;
    let mean = |x: usize, y: usize, channel: usize| {
        let rows = (y * SHRINK..(y + 1) * SHRINK).map(|row| row * across + x * SHRINK);
        let sum: u32 = rows
            .flat_map(|start| start..start + SHRINK)
            .map(|pixel| u32::from(large.rgba[pixel * 4 + channel]))
            .sum();
        (sum as f64 / (SHRINK * SHRINK) as f64).round() as u8
    };
    let places = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    Picture {
        size: PREVIEW,
        rgba: places
            .flat_map(|(x, y)| [0, 1, 2, 3].map(|channel| mean(x, y, channel)))
            .collect(),
    }
}
