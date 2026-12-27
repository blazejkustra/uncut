//! The frames that agents see: of the edit as its export draws them, and of single files.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use uncut_agent::hosts::{
    Edit, FileFrames, FileInfo, FileKind, FrameRenderer, FramesAsked, FramesDrawn, Measuring,
    Picture as Encoded, ReadFrame, SamplesAsked, ShownWords,
};
use uncut_core::Timeline;
use uncut_engine::{Inspector, Reading};
use uncut_media::probe::{describe_failure, probe_file, project_probe, svg_size};
use uncut_media::{Cancel, MediaError};
use uncut_model::MediaKind;
use uncut_protocol::Answer;
use uncut_render::Picture;
use uncut_scene::{Color, Node, NodeContent};

use super::measure::{Motion, grey_of};
use super::one_clip::{file_as_media, film_of};
use super::pictures::{Filling, jpeg, png};
use super::{Bench, Studio, measure};

/// Longer than the graphics of a usual film take.
const REHEARSAL: Duration = Duration::from_secs(15);
const STOPPED: &str = "it was stopped";
/// The frames of a file that is looked at alone, for each second.
const FILE_RATE: f64 = 30.0;

const LARGEST_SVG: u64 = 5 * 1024 * 1024;
const SVG_SIZE: (u32, u32) = (640, 360);
const GREY: Color = Color([
    0x80 as f32 / 255.0,
    0x80 as f32 / 255.0,
    0x80 as f32 / 255.0,
    1.0,
]);
/// How much of the grey a drawing takes at most.
const SVG_ROOM: (f64, f64) = (0.8, 0.7);

impl FrameRenderer for Studio {
    fn draw(&self, asked: FramesAsked) -> Answer<FramesDrawn> {
        self.with_backwards(asked.edit.clone(), move |bench, cancel| {
            draw(bench, &asked, cancel)
        })
    }

    fn draw_file(&self, asked: FileFrames) -> Answer<Encoded> {
        self.work(move |bench, cancel| draw_file(bench, &asked, cancel))
    }

    fn look_at(&self, file: PathBuf) -> Answer<FileInfo> {
        self.work(move |bench, _| look_at(bench, &file))
    }

    fn draw_svg(&self, file: PathBuf) -> Answer<Encoded> {
        self.work(move |bench, _| draw_svg(bench, &file))
    }

    fn sample(&self, asked: SamplesAsked) -> Answer<Vec<(i64, Vec<u8>)>> {
        self.with_backwards(asked.edit.clone(), move |bench, cancel| {
            sample(bench, &asked, cancel)
        })
    }

    fn measure(&self, edit: Edit, what: Measuring) -> Answer<Option<Value>> {
        self.with_backwards(edit.clone(), move |bench, cancel| {
            measure::measure(bench, &edit, &what, cancel)
        })
    }
}

pub(super) fn go_on(cancel: &Cancel) -> Result<(), String> {
    match cancel.is_cancelled() {
        true => Err(STOPPED.to_owned()),
        false => Ok(()),
    }
}

fn draw(bench: &mut Bench, asked: &FramesAsked, cancel: &Cancel) -> Result<FramesDrawn, String> {
    let timeline = Arc::new(Timeline::new(&asked.edit.project));
    let mut drawn = FramesDrawn::default();
    let mut filling = match &asked.sheet {
        Some(sheet) => Some((sheet.grid.cell, Filling::begin(bench, sheet)?)),
        None => None,
    };
    let mut motion = asked.is_run.then(|| Motion::new(asked.size));
    for frame in &asked.frames {
        go_on(cancel)?;
        if let Some(motion) = &mut motion {
            let picture = bench.grab(&asked.edit, &timeline, *frame, asked.size)?;
            motion.add(*frame as i64, &picture);
        }
        match &mut filling {
            Some((cell, filling)) => {
                filling.add(&bench.grab(&asked.edit, &timeline, *frame, *cell)?);
            }
            None => {
                let picture = bench.grab(&asked.edit, &timeline, *frame, asked.size)?;
                drawn.pictures.push(jpeg(&picture)?);
            }
        }
    }
    if let Some((_, filling)) = filling {
        drawn.pictures.push(filling.finish()?);
    }
    if let Some(motion) = motion {
        (drawn.shakes, drawn.slivers) = motion.finish();
    }
    if asked.is_look {
        look(
            bench.inspector(&asked.edit),
            &timeline,
            asked,
            &mut drawn,
            cancel,
        );
    }
    Ok(drawn)
}

fn sample(
    bench: &mut Bench,
    asked: &SamplesAsked,
    cancel: &Cancel,
) -> Result<Vec<(i64, Vec<u8>)>, String> {
    let timeline = Arc::new(Timeline::new(&asked.edit.project));
    let start = Instant::now();
    let mut samples = Vec::new();
    for frame in &asked.frames {
        go_on(cancel)?;
        if start.elapsed() > asked.within {
            break;
        }
        let picture = bench.grab(&asked.edit, &timeline, *frame as f64, asked.size)?;
        samples.push((*frame, grey_of(&picture)));
    }
    Ok(samples)
}

fn look(
    inspector: &mut Inspector,
    timeline: &Timeline,
    asked: &FramesAsked,
    drawn: &mut FramesDrawn,
    cancel: &Cancel,
) {
    let read = asked.frames.iter();
    drawn.read = read
        .map(|frame| read_frame(inspector.read(timeline, *frame)))
        .collect();
    drawn.broken = inspector.rehearse(timeline, REHEARSAL, cancel);
}

fn read_frame(reading: Reading) -> ReadFrame {
    let words = reading.lines.into_iter().map(|line| ShownWords {
        text: line.text,
        font_size: line.font_size,
        opacity: line.opacity,
        blur: line.blur,
    });
    ReadFrame {
        words: words.collect(),
        has_unread: reading.unread > 0,
        left_out: reading.left_out,
    }
}

fn draw_file(bench: &mut Bench, asked: &FileFrames, cancel: &Cancel) -> Result<Encoded, String> {
    let media = file_as_media(&asked.file, MediaKind::Video);
    let folder = asked.file.parent().unwrap_or(&asked.file);
    let edit = film_of(folder, media, asked.size, FILE_RATE);
    let timeline = Arc::new(Timeline::new(&edit.project));
    let mut filling = Filling::begin(bench, &asked.sheet)?;
    for seconds in &asked.seconds {
        go_on(cancel)?;
        let frame = seconds * FILE_RATE;
        filling.add(&bench.grab(&edit, &timeline, frame, asked.sheet.grid.cell)?);
    }
    filling.finish()
}

fn look_at(bench: &Bench, file: &Path) -> Result<FileInfo, String> {
    let probe = probe_file(&bench.tools, file);
    let probe = probe.map_err(|error| why_unread(&error))?;
    let shown = project_probe(&probe, FILE_RATE);
    let size = shown.width.zip(shown.height);
    Ok(FileInfo {
        kind: match probe.kind {
            MediaKind::Video => FileKind::Video,
            MediaKind::Image => FileKind::Picture,
            MediaKind::Audio => FileKind::Sound,
        },
        size: size.map(|(width, height)| (width as u32, height as u32)),
        seconds: probe.duration_seconds,
    })
}

fn why_unread(error: &MediaError) -> String {
    match error {
        MediaError::NotFound(_) => "no such file".to_owned(),
        MediaError::Unsupported(_) => "not a format Uncut can read yet".to_owned(),
        error => describe_failure(error).trim_end_matches('.').to_owned(),
    }
}

fn draw_svg(bench: &mut Bench, file: &Path) -> Result<Encoded, String> {
    let missing = |_| "the file is missing".to_owned();
    let length = std::fs::metadata(file).map_err(missing)?.len();
    if length > LARGEST_SVG {
        return Err("over 5 MB".to_owned());
    }
    let text = std::fs::read(file).map_err(missing)?;
    let text = String::from_utf8_lossy(&text);
    let (width, height) = svg_size(&text).ok_or("it has no size of its own")?;
    let drawn = bench
        .sketcher()?
        .draw(&[in_the_middle(&text, (width, height))], GREY, SVG_SIZE);
    let drawn: Picture = drawn.map_err(|error| error.to_string())?;
    png(&drawn)
}

fn in_the_middle(markup: &str, (width, height): (u32, u32)) -> Node {
    let (width, height) = (f64::from(width.max(1)), f64::from(height.max(1)));
    let (across, down) = (f64::from(SVG_SIZE.0), f64::from(SVG_SIZE.1));
    let scale = (across * SVG_ROOM.0 / width).min(down * SVG_ROOM.1 / height);
    let markup = NodeContent::Svg {
        markup: markup.into(),
    };
    Node {
        x: (across - width * scale) / 2.0,
        y: (down - height * scale) / 2.0,
        w: Some(width * scale),
        h: Some(height * scale),
        ..Node::new(markup)
    }
}
