//! What composing costs: `compose_load <seconds> <width> <height> <layers> <file>` plays that many
//! layers of a file at 60 pictures a second without a window, as large as asked. Every 10 seconds it
//! prints the pictures so far, the time each took and the memory of this process.
//! `judge/load/usage.py` measures the processors meanwhile.
#![cfg(target_os = "macos")]

use std::error::Error;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_core::clip_box::{ClipBox, Rect};
use uncut_core::moves::Motion;
use uncut_core::transition::TransitionEffect;
use uncut_mac::decode::mac_decoders;
use uncut_mac::import::native_importer;
use uncut_media::tools::Tools;
use uncut_media::{FrameSource, LaneOptions, MediaAddress, MediaFile, MediaTime, Taken};
use uncut_model::Fit;
use uncut_render::{Compositor, Content, FramePlan, FrameSet, Gpu, Layer, LayerId, Slot, Target};
use wgpu::{TextureFormat, TextureUsages};

const TICK: Duration = Duration::from_nanos(16_666_667);
const REPORT_EVERY: Duration = Duration::from_secs(10);

type Failure = Box<dyn Error>;

fn main() -> Result<(), Failure> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [seconds, width, height, layers, path] = &arguments[..] else {
        return Err("seconds, width, height, layers, file".into());
    };
    let size: (u32, u32) = (width.parse()?, height.parse()?);
    let layers: usize = layers.parse()?;
    let address = MediaAddress::File(PathBuf::from(path));
    let file = MediaFile::open(&address, &Tools::from_environment())?;
    let lanes = (0..layers)
        .map(|_| open(&file))
        .collect::<Result<Vec<_>, _>>()?;
    play(&lanes, size, Duration::from_secs(seconds.parse()?))
}

fn open(file: &Arc<MediaFile>) -> Result<Box<dyn FrameSource>, Failure> {
    let options = LaneOptions {
        first: MediaTime::ZERO,
        ahead: 6,
        size: None,
        wake: None,
    };
    let lane = mac_decoders().open(file, options)?;
    lane.wait(MediaTime::ZERO, Duration::from_secs(5))?;
    Ok(lane)
}

/// Made on a thread of its own, as the app does while it starts.
fn warm_compositor(gpu: &Arc<Gpu>) -> Result<Compositor, Failure> {
    let gpu = Arc::clone(gpu);
    let maker = std::thread::spawn(move || {
        let start = Instant::now();
        let importer = native_importer(&gpu).map_err(|error| error.to_string())?;
        let mut compositor = Compositor::new(gpu, importer).map_err(|error| error.to_string())?;
        let made = start.elapsed();
        let warmed = compositor.warm_up(TextureFormat::Bgra8Unorm);
        warmed.map_err(|error| error.to_string())?;
        let (made, all) = (made.as_millis(), start.elapsed().as_millis());
        println!("compositor made in {made} ms, warm after {all} ms");
        Ok::<_, String>(compositor)
    });
    Ok(maker
        .join()
        .map_err(|_| "the compositor's thread failed")??)
}

fn play(lanes: &[Box<dyn FrameSource>], size: (u32, u32), length: Duration) -> Result<(), Failure> {
    let gpu = Gpu::new()?;
    let mut compositor = warm_compositor(&gpu)?;
    let screen = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: TextureFormat::Bgra8Unorm,
        usage: TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = screen.create_view(&wgpu::TextureViewDescriptor::default());
    let target = Target {
        view: &view,
        format: TextureFormat::Bgra8Unorm,
        size,
        picture: rect(size),
        letterbox: [0.0, 0.0, 0.0, 1.0],
    };
    let plan = plan(lanes.len());
    let round = lanes[0].info().end.seconds();
    let (started, mut reported) = (Instant::now(), Instant::now());
    let (mut drawn, mut missed, mut busy) = (0_u32, 0, Vec::new());
    println!("process {}", std::process::id());
    while started.elapsed() < length {
        let due = TICK * drawn;
        std::thread::sleep(due.saturating_sub(started.elapsed()));
        let at = MediaTime::from_seconds(due.as_secs_f64() % round);
        if at.seconds() < TICK.as_secs_f64() {
            lanes.iter().for_each(|lane| lane.seek(at));
        }
        let mut frames = FrameSet::default();
        for (index, lane) in lanes.iter().enumerate() {
            let taken = lane.take(at);
            missed += u32::from(!matches!(taken, Taken::Exact(_)));
            if let Taken::Exact(frame) | Taken::Earlier(frame) = taken {
                let id = LayerId {
                    item: index.to_string(),
                    slot: Slot::Picture,
                };
                frames.0.push((id, frame));
            }
        }
        let start = Instant::now();
        let submission = compositor.compose(&plan, &frames, &target)?;
        let submitted = start.elapsed();
        gpu.wait(Some(submission))?;
        busy.push((submitted, start.elapsed()));
        if drawn == 0 {
            println!(
                "first picture done after {} ms",
                start.elapsed().as_millis()
            );
        }
        drawn += 1;
        if reported.elapsed() >= REPORT_EVERY {
            reported = Instant::now();
            report(drawn, missed, &mut busy);
        }
    }
    report(drawn, missed, &mut busy);
    Ok(())
}

/// Layers of the same size over each other, each half as strong as the one below.
fn plan(layers: usize) -> FramePlan {
    let whole = rect((1920, 1080));
    let layer = |index: usize| Layer {
        item: index.to_string(),
        content: Content::Footage,
        clip_box: Some(ClipBox {
            area: whole,
            fit: Fit::Fill,
            scale: 1.0,
            grown: 1.0,
            opacity: 1.0,
            radius: 0.0,
            content: whole,
        }),
        resting_area: None,
        opacity: 1.0 / (index + 1) as f64,
        motion: Motion::default(),
        cut: TransitionEffect::default(),
        effects: None,
        faces: Vec::new(),
        matte: None,
        shaders: Vec::new(),
        local: 0.0,
        seconds: 0.0,
    };
    FramePlan {
        canvas: (1920, 1080),
        background: [0.0, 0.0, 0.0, 1.0],
        layers: (0..layers).map(layer).collect(),
    }
}

fn rect(size: (u32, u32)) -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        w: f64::from(size.0),
        h: f64::from(size.1),
    }
}

fn report(drawn: u32, missed: u32, busy: &mut Vec<(Duration, Duration)>) {
    let median = |mut times: Vec<Duration>| {
        times.sort();
        times[times.len() / 2].as_secs_f64() * 1000.0
    };
    let submitted = median(busy.iter().map(|times| times.0).collect());
    let done = median(busy.iter().map(|times| times.1).collect());
    let slowest = busy.iter().map(|times| times.1).max().unwrap_or_default();
    busy.clear();
    println!(
        "{drawn} pictures, {missed} missed | submitted after {submitted:.2} ms, done after {done:.2} ms, slowest {:.2} ms | {}",
        slowest.as_secs_f64() * 1000.0,
        footprint()
    );
}

fn footprint() -> String {
    let output = Command::new("footprint")
        .arg(std::process::id().to_string())
        .output();
    let text = output.map_or_else(|_| Vec::new(), |output| output.stdout);
    let text = String::from_utf8_lossy(&text);
    let line = text.lines().find_map(|line| line.split_once("Footprint: "));
    let size = line.and_then(|(_, rest)| rest.split_once(" ("));
    size.map_or("unknown".into(), |(size, _)| size.to_owned())
}
