//! What frames of the fixed scenes, components, effects and transitions cost, while they move and while they stand still.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use uncut_core::Timeline;
use uncut_core::clip_box::Rect;
use uncut_render::{Compositor, FramePlan, FrameSet, Target};
use wgpu::{Extent3d, Texture, TextureDescriptor, TextureDimension, TextureFormat, TextureUsages};

use crate::draw::{Artist, project_in};
use crate::scenes::{self, FPS, Stage};
use crate::{Cli, Folders, SETS, Set, cases};

const SIZES: [(&str, (u32, u32)); 2] = [("1080p", (1920, 1080)), ("4K", (3840, 2160))];
const FORMAT: TextureFormat = TextureFormat::Bgra8Unorm;
/// Of a scene or component, while it moves.
const MOST_FRAMES: usize = 60;
/// Frames that show the same as the one before.
const STILL_FRAMES: usize = 20;
/// The first of the sets that are measured.
const COMPONENTS: usize = 1;
const EFFECT: &str = "effect";
/// Frames of its clip before and after the case of an effect.
const AROUND_AN_EFFECT: f64 = 2.0;
const FEWEST_FRAMES: usize = 12;
const WORST: usize = 5;

/// What frames of one thing took, by the size they were drawn at.
struct Cost {
    name: String,
    size: &'static str,
    moving: Taken,
    still: Taken,
}

/// Times of frames in milliseconds: working out what to draw, telling the GPU, and the GPU.
#[derive(Default)]
struct Taken {
    planned: Vec<f64>,
    composed: Vec<f64>,
    drawn: Vec<f64>,
}

impl Taken {
    fn add(&mut self, planned: Duration, [composed, drawn]: [Duration; 2]) {
        self.planned.push(planned.as_secs_f64() * 1000.0);
        self.composed.push(composed.as_secs_f64() * 1000.0);
        self.drawn.push(drawn.as_secs_f64() * 1000.0);
    }

    /// Of the median frame.
    fn whole(&self) -> f64 {
        median(&self.planned) + median(&self.composed) + median(&self.drawn)
    }
}

impl fmt::Display for Taken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for times in [&self.planned, &self.composed, &self.drawn] {
            write!(f, "\t{:.2}\t{:.2}", median(times), slowest(times))?;
        }
        Ok(())
    }
}

fn median(times: &[f64]) -> f64 {
    let mut times = times.to_vec();
    times.sort_by(f64::total_cmp);
    times.get(times.len() / 2).copied().unwrap_or_default()
}

fn slowest(times: &[f64]) -> f64 {
    times.iter().copied().fold(0.0, f64::max)
}

pub fn measure(cli: &Cli) -> Result<bool> {
    let mut costs = Vec::new();
    for (name, size) in SIZES {
        measure_scenes(cli, name, size, &mut costs)?;
        measure_films(cli, name, size, &mut costs)?;
    }
    println!(
        "ms per frame: median and slowest of planning, composing and the GPU; moving, then still"
    );
    for cost in &costs {
        println!("{}\t{}{}{}", cost.name, cost.size, cost.moving, cost.still);
    }
    for (name, _) in SIZES {
        let mut of_size: Vec<_> = costs.iter().filter(|cost| cost.size == name).collect();
        of_size.sort_by(|a, b| b.moving.whole().total_cmp(&a.moving.whole()));
        println!("worst at {name}");
        for cost in of_size.iter().take(WORST) {
            println!("  {:<28} {:.2} ms", cost.name, cost.moving.whole());
        }
    }
    Ok(true)
}

fn measure_scenes(
    cli: &Cli,
    size_name: &'static str,
    size: (u32, u32),
    costs: &mut Vec<Cost>,
) -> Result<()> {
    let mut stage = Stage::new(cli.judge.join("scenes"))?;
    let screen = Screen::new(&stage.compositor, size);
    for scene in scenes::read(&cli.judge.join("scenes.tsv"))? {
        if !scene.name.contains(&cli.only) {
            continue;
        }
        let mut script = stage.load(&scene)?;
        let frames = (scene.duration * FPS) as usize;
        let mut cost = Cost::of(&scene.name, size_name);
        let nothing = FrameSet::default();
        for frame in spread(frames) {
            let seconds = frame as f64 / FPS;
            let started = Instant::now();
            let plan = Stage::plan(&mut script, seconds)?;
            let planned = started.elapsed();
            let taken = screen.compose(&mut stage.compositor, &plan, &nothing)?;
            cost.moving.add(planned, taken);
        }
        for _ in 0..STILL_FRAMES {
            let started = Instant::now();
            let plan = Stage::plan(&mut script, scene.duration)?;
            let planned = started.elapsed();
            let taken = screen.compose(&mut stage.compositor, &plan, &nothing)?;
            cost.still.add(planned, taken);
        }
        costs.push(cost);
    }
    Ok(())
}

fn measure_films(
    cli: &Cli,
    size_name: &'static str,
    size: (u32, u32),
    costs: &mut Vec<Cost>,
) -> Result<()> {
    let mut artist = Artist::new(cli.native)?;
    let screen = Screen::new(&artist.compositor, size);
    for set in &SETS[COMPONENTS..] {
        for (look, stretch) in stretches(cli, set)? {
            let mut cost = Cost::of(&look, size_name);
            let still = std::iter::repeat_n(stretch.last, STILL_FRAMES + 1);
            let folder = &stretch.folder;
            let moving = stretch.frames().into_iter();
            run(&mut artist, &screen, folder, moving, &mut cost.moving)?;
            run(&mut artist, &screen, folder, still, &mut cost.still)?;
            costs.push(cost);
        }
    }
    Ok(())
}

/// The part of a film that shows one thing.
struct Stretch {
    folder: PathBuf,
    first: f64,
    last: f64,
}

impl Stretch {
    fn frames(&self) -> Vec<f64> {
        let count = ((self.last - self.first) as usize).max(1);
        let once = spread(count).map(|frame| self.first + frame as f64);
        let once: Vec<_> = once.collect();
        let rounds = FEWEST_FRAMES.div_ceil(once.len());
        once.repeat(rounds)
    }
}

/// From the first to the last case of one thing. An effect has one case in the middle of its clip.
fn stretches(cli: &Cli, set: &Set) -> Result<BTreeMap<String, Stretch>> {
    let folders = Folders::of(cli, set);
    let mut looks = BTreeMap::new();
    for case in cases::read(&cli.judge.join(set.list))? {
        let is_effect = case.rule == EFFECT;
        let look = match case.name.rsplit_once('-') {
            Some((look, _)) if !is_effect => look,
            _ => &case.name,
        };
        let Some(folder) = folders.of_case(&case) else {
            continue;
        };
        if !look.contains(&cli.only) {
            continue;
        }
        let around = if is_effect { AROUND_AN_EFFECT } else { 0.0 };
        let (first, last) = (case.frame - around, case.frame + around);
        let stretch = looks.entry(look.to_owned()).or_insert_with(|| Stretch {
            folder: folder.join(&case.project),
            first,
            last,
        });
        stretch.first = stretch.first.min(first);
        stretch.last = stretch.last.max(last);
    }
    Ok(looks)
}

fn run(
    artist: &mut Artist,
    screen: &Screen,
    folder: &Path,
    frames: impl Iterator<Item = f64>,
    taken: &mut Taken,
) -> Result<()> {
    let project = Arc::new(project_in(folder)?);
    let timeline = Timeline::new(&project);
    let mut shown = (Vec::new(), FrameSet::default());
    for frame in frames {
        let started = Instant::now();
        let prepared = artist.prepare(folder, &timeline, frame)?;
        let planned = started.elapsed();
        if prepared.wanted != shown.0 {
            let pictures = artist.frames_of(folder, &project, &prepared.wanted)?;
            shown = (prepared.wanted, pictures);
        }
        let times = screen.compose(&mut artist.compositor, &prepared.plan, &shown.1)?;
        taken.add(planned, times);
    }
    Ok(())
}

/// Frames over the whole length, two by two so that each has one that comes right before it.
fn spread(count: usize) -> impl Iterator<Item = usize> {
    let pairs = (MOST_FRAMES / 2).min(count.div_ceil(2));
    let step = count as f64 / pairs as f64;
    (0..pairs).flat_map(move |pair| {
        let start = (pair as f64 * step) as usize;
        [start, start + 1]
    })
}

impl Cost {
    fn of(name: &str, size: &'static str) -> Self {
        Self {
            name: name.to_owned(),
            size,
            moving: Taken::default(),
            still: Taken::default(),
        }
    }
}

struct Screen {
    texture: Texture,
    size: (u32, u32),
}

impl Screen {
    fn new(compositor: &Compositor, size: (u32, u32)) -> Self {
        let texture = compositor.gpu().device.create_texture(&TextureDescriptor {
            label: Some("screen"),
            size: Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Self { texture, size }
    }

    /// How long telling the GPU took, and how long the GPU then took.
    fn compose(
        &self,
        compositor: &mut Compositor,
        plan: &FramePlan,
        frames: &FrameSet,
    ) -> Result<[Duration; 2]> {
        let target = Target {
            view: &self.texture.create_view(&Default::default()),
            format: FORMAT,
            size: self.size,
            picture: Rect {
                x: 0.0,
                y: 0.0,
                w: self.size.0.into(),
                h: self.size.1.into(),
            },
            letterbox: [0.0; 4],
        };
        let started = Instant::now();
        let submission = compositor.compose(plan, frames, &target)?;
        let composed = started.elapsed();
        compositor.gpu().wait(Some(submission))?;
        Ok([composed, started.elapsed() - composed])
    }
}
