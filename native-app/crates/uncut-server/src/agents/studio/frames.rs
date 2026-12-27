//! The frames that agents see: of the edit as its export draws them, and of single files.

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use uncut_agent::hosts::{
    Broken, Edit, FileFrames, FileInfo, FileKind, FrameRenderer, FramesAsked, FramesDrawn,
    Measuring, Picture as Encoded, ReadFrame, Sample, Sampled, SamplesAsked, ShownWords,
};
use uncut_core::Timeline;
use uncut_engine::Reading;
use uncut_media::probe::{describe_failure, probe_file, project_probe};
use uncut_media::{Cancel, MediaError};
use uncut_model::MediaKind;
use uncut_protocol::{Answer, LogoSlot};
use uncut_render::Picture;

use super::logo::draw_logo;
use super::measure::{Motion, grey_of};
use super::one_clip::{file_as_media, film_of};
use super::pictures::{Filling, jpeg};
use super::{Bench, Studio, measure};

/// Longer than the graphics of a usual film take.
const REHEARSAL: Duration = Duration::from_secs(15);
const STOPPED: &str = "it was stopped";
/// The frames of a file that is looked at alone, for each second.
const FILE_RATE: f64 = 30.0;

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

    fn draw_logo(&self, file: PathBuf, slot: LogoSlot) -> Answer<Encoded> {
        self.work(move |bench, _| draw_logo(bench, &file, slot))
    }

    fn sample(&self, asked: SamplesAsked) -> Answer<Sampled> {
        self.with_backwards(asked.edit.clone(), move |bench, cancel| {
            sample(bench, &asked, cancel)
        })
    }

    fn rehearse(&self, edit: Edit, frames: Option<Range<i64>>) -> Answer<Option<Broken>> {
        self.work(move |bench, cancel| {
            let timeline = Timeline::new(&edit.project);
            let range = frames.map_or(0.0..f64::INFINITY, |it| it.start as f64..it.end as f64);
            let inspector = bench.inspector(&edit);
            let stopped = inspector.rehearse(&timeline, range, REHEARSAL, cancel);
            Ok(stopped.map(|(frame, why)| Broken {
                frame: frame as i64,
                why,
            }))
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
            Some((cell, filling)) if asked.is_blurred => {
                filling.add(&bench.grab_blurred(&asked.edit, &timeline, *frame, *cell)?);
            }
            Some((cell, filling)) => {
                filling.add(&bench.grab(&asked.edit, &timeline, *frame, *cell)?);
            }
            None if asked.is_run => {}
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
        let inspector = bench.inspector(&asked.edit);
        let read = asked.frames.iter();
        drawn.read = read
            .map(|frame| read_frame(inspector.read(&timeline, *frame)))
            .collect();
    }
    Ok(drawn)
}

fn sample(bench: &mut Bench, asked: &SamplesAsked, cancel: &Cancel) -> Result<Sampled, String> {
    let SamplesAsked { edit, runs, .. } = asked;
    let timeline = Arc::new(Timeline::new(&edit.project));
    let canvas = &edit.project.canvas;
    let full = (canvas.width as u32, canvas.height as u32);
    let mut motions: Vec<_> = runs.iter().map(|run| (run, Motion::new(full))).collect();
    let small: BTreeSet<_> = asked.frames.iter().copied().collect();
    let mut frames = small.clone();
    frames.extend(runs.iter().cloned().flatten());
    let start = Instant::now();
    let mut sampled = Sampled::default();
    for frame in frames {
        go_on(cancel)?;
        if start.elapsed() > asked.within {
            break;
        }
        if small.contains(&frame) {
            let picture = bench.grab(edit, &timeline, frame as f64, asked.size)?;
            sampled.samples.push(Sample {
                frame,
                grey: grey_of(&picture),
                colour: colour_of(&picture),
            });
        }
        if runs.iter().any(|run| run.contains(&frame)) {
            let picture = bench.grab(edit, &timeline, frame as f64, full)?;
            let around = motions.iter_mut().filter(|(run, _)| run.contains(&frame));
            for (_, motion) in around {
                motion.add(frame, &picture);
            }
        }
    }
    for (_, motion) in motions {
        let (shakes, slivers) = motion.finish();
        sampled.shakes.extend(shakes.into_iter().next());
        sampled.slivers.extend(slivers);
    }
    Ok(sampled)
}

fn colour_of(picture: &Picture) -> Vec<u8> {
    let (pixels, _) = picture.rgba.as_chunks::<4>();
    let colour = |[r, g, b, _]: &[u8; 4]| r.max(g).max(b) - r.min(g).min(b);
    pixels.iter().map(colour).collect()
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

pub(super) fn look_at(bench: &Bench, file: &Path) -> Result<FileInfo, String> {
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
