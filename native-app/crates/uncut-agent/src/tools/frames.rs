//! `render_frames`: frames of the edit as the export draws them, loose or on a sheet, and runs of
//! frames where the smallest shakes are looked for.

use serde_json::Value;
use uncut_compat::number::{round, to_fixed};
use uncut_core::Layout;
use uncut_model::{Canvas, Frame, Project};

use super::arguments::{count, given};
use super::legible::Floor;
use super::sheets::{clock, frame_grid, grid_of};
use super::{Arguments, Call, ToolAnswer, ToolPart};
use crate::hosts::{
    Broken, Edit, FrameRenderer, FramesAsked, FramesDrawn, Grid, ReadFrame, Shake, Sheet, Sliver,
};

pub(super) const NOT_HERE: &str = "This build of Uncut can't draw frames.";
const MOST_FRAMES: usize = 12;
/// More of them go on a sheet.
const MOST_LOOSE: usize = 4;
const LONGEST_RUN: i64 = 48;
const LONGEST_EDGE: f64 = 768.0;
/// As in a feed on a phone.
const PHONE: f64 = 360.0;
const MOST_FINDINGS: usize = 4;
pub(super) const FIX_GRAPHIC: &str = "Fix the graphic: the export calls render(t) for every frame in order (and each motion-blur sub-frame), so whatever throws on any frame stops it.";
const BAD_RUN: &str = "run must be { start, count }: a frame from 0 and 2 to 48 frames.";

pub async fn render(call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().frames.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let drawn = match given(&call.arguments, "run") {
        Some(run) => draw_run(&call, run, &*host).await,
        None => draw_frames(&call, &*host).await,
    };
    drawn.unwrap_or_else(ToolAnswer::refused)
}

/// The numbers of frames a tool was given: 1 to 12 of them.
pub(super) fn frames_given(arguments: &Arguments) -> Result<Vec<i64>, String> {
    let frames = given(arguments, "frames").and_then(Value::as_array);
    let frames: Option<Vec<_>> = frames.and_then(|list| list.iter().map(count).collect());
    frames
        .filter(|frames| (1..=MOST_FRAMES).contains(&frames.len()))
        .ok_or_else(|| {
            format!("frames must be 1 to {MOST_FRAMES} frame numbers (integers from 0).")
        })
}

/// The last frame that is drawn. The first one also of an empty timeline.
pub(super) fn last_frame(project: &Project) -> i64 {
    (Layout::new(&project.tracks).duration as i64 - 1).max(0)
}

/// The size drawn when a picture is `width` wide.
pub(super) fn size_of(canvas: &Canvas, width: f64) -> (u32, u32) {
    let even = |length: f64| (round(length / 2.0) * 2.0).max(2.0);
    let width = even(width);
    let height = even(width * canvas.height / canvas.width);
    (width as u32, height as u32)
}

fn scale_of(canvas: &Canvas, frames: usize, arguments: &Arguments, is_phone: bool) -> f64 {
    if is_phone {
        return (PHONE / canvas.width).min(1.0);
    }
    let usual = (LONGEST_EDGE / canvas.width.max(canvas.height)).min(1.0);
    let asked = given(arguments, "scale").and_then(Value::as_f64);
    match asked.filter(|scale| *scale > 0.0 && *scale <= 1.0) {
        Some(asked) if frames == 1 => asked,
        Some(asked) => asked.min(usual),
        None => usual,
    }
}

pub(super) fn captions(frames: &[i64], fps: f64) -> Vec<String> {
    let numbered = frames.iter().enumerate();
    numbered
        .map(|(place, frame)| {
            let time = clock(*frame as f64 / fps);
            format!("{}   f {frame}   {time}", place + 1)
        })
        .collect()
}

pub(super) fn cell_lines(frames: &[i64], fps: f64) -> Vec<String> {
    let numbered = frames.iter().enumerate();
    numbered
        .map(|(place, frame)| {
            let time = clock(*frame as f64 / fps);
            format!("{}: frame {frame} ({time})", place + 1)
        })
        .collect()
}

pub(super) fn with_pictures(text: String, drawn: FramesDrawn) -> ToolAnswer {
    let pictures = drawn.pictures.into_iter().map(ToolPart::Picture);
    ToolAnswer {
        parts: std::iter::once(ToolPart::Text(text))
            .chain(pictures)
            .collect(),
        is_error: false,
    }
}

async fn draw_frames(call: &Call, host: &dyn FrameRenderer) -> Result<ToolAnswer, String> {
    let asked = frames_given(&call.arguments)?;
    let project = &call.view.project;
    let canvas = &project.canvas;
    let is_phone = super::arguments::is_on(&call.arguments, "phone");
    let is_loose = given(&call.arguments, "sheet") == Some(&Value::Bool(false));
    let last = last_frame(project);
    let frames: Vec<_> = asked.iter().map(|frame| (*frame).min(last)).collect();
    let grid = (frames.len() > MOST_LOOSE && !is_loose && !is_phone)
        .then(|| frame_grid(frames.len(), canvas.width / canvas.height));
    let scale = scale_of(canvas, frames.len(), &call.arguments, is_phone);
    let size = size_of(canvas, round(canvas.width * scale).max(64.0));
    let sheet = grid.clone().map(|grid| Sheet {
        captions: captions(&frames, canvas.fps),
        grid,
    });
    let drawn = host.draw(FramesAsked {
        edit: Edit::of(&call.view),
        frames: frames.iter().map(|frame| *frame as Frame).collect(),
        size,
        sheet,
        is_look: true,
        is_run: false,
        is_blurred: false,
    });
    let drawn = drawn.await.map_err(couldnt_draw)?;
    let broken = host.rehearse(Edit::of(&call.view), None).await;
    let broken = broken.map_err(couldnt_draw)?;
    let floor = Floor::of(&call.caller.request().await, canvas.height);
    let notes = notes_of(&asked, &frames, &drawn, broken.as_ref(), floor);
    let revision = call.view.revision;
    let text = match grid {
        Some(grid) => {
            let lines = cell_lines(&frames, canvas.fps).join("\n");
            format!(
                "{}{notes}\n{lines}",
                sheet_line(&grid, frames.len(), revision)
            )
        }
        None => {
            let shown: Vec<_> = frames.iter().map(i64::to_string).collect();
            let plural = if frames.len() == 1 { "" } else { "s" };
            format!(
                "Frame{plural} {} of the edit (revision {revision}) at {}×{}, drawn as the export draws them, in that order.{notes}",
                shown.join(", "),
                size.0,
                size.1
            )
        }
    };
    Ok(with_pictures(text, drawn))
}

fn couldnt_draw(refusal: uncut_protocol::Refusal) -> String {
    format!("Couldn't render the frames: {}", refusal.message)
}

fn sheet_line(grid: &Grid, count: usize, revision: i64) -> String {
    let (width, height) = grid.size;
    let (cell_width, cell_height) = grid.cell;
    format!(
        "One sheet of {count} frames of the edit (revision {revision}), {} columns, {width}×{height}, each cell {cell_width}×{cell_height} and labelled with its frame and time, read left to right, top to bottom, drawn as the export draws them. For one frame bigger: render_frames {{frames:[n]}} (add scale:1 for full size); for every frame as its own image: the same call with sheet:false.",
        grid.columns
    )
}

fn notes_of(
    asked: &[i64],
    frames: &[i64],
    drawn: &FramesDrawn,
    broken: Option<&Broken>,
    floor: Floor,
) -> String {
    let moved = asked
        .iter()
        .zip(frames)
        .filter(|(asked, shown)| asked != shown);
    let mut notes: Vec<_> = moved
        .map(|(asked, shown)| {
            format!("frame {asked} is past the last frame, so frame {shown} is shown for it")
        })
        .collect();
    for left_out in drawn
        .read
        .iter()
        .flat_map(|read: &ReadFrame| &read.left_out)
    {
        if !notes.contains(left_out) {
            notes.push(left_out.clone());
        }
    }
    let mut text = match notes.is_empty() {
        true => String::new(),
        false => format!(" Note: {}.", notes.join("; ")),
    };
    if let Some(Broken { why, .. }) = broken {
        text += &format!(" {why}. {FIX_GRAPHIC}");
    }
    if let Some(note) = floor.note(frames, &drawn.read) {
        text += &format!(" {note}");
    }
    text
}

async fn draw_run(
    call: &Call,
    run: &Value,
    host: &dyn FrameRenderer,
) -> Result<ToolAnswer, String> {
    if given(&call.arguments, "frames").is_some() {
        return Err("Pass frames or run, not both.".into());
    }
    let start = run.get("start").and_then(count).ok_or(BAD_RUN)?;
    let length = run.get("count").and_then(count);
    let length = length
        .filter(|length| (2..=LONGEST_RUN).contains(length))
        .ok_or(BAD_RUN)?;
    let project = &call.view.project;
    let canvas = &project.canvas;
    let end = Layout::new(&project.tracks).duration as i64;
    if start >= end {
        return Err(format!(
            "The edit is {end} frames long; the run starts after its end."
        ));
    }
    let frames: Vec<_> = (start..end.min(start + length)).collect();
    let captions = frames.iter().map(|frame| {
        let time = clock(*frame as f64 / canvas.fps);
        format!("f {frame}   {time}")
    });
    let drawn = host.draw(FramesAsked {
        edit: Edit::of(&call.view),
        frames: frames.iter().map(|frame| *frame as Frame).collect(),
        size: (canvas.width as u32, canvas.height as u32),
        sheet: Some(Sheet {
            grid: grid_of(frames.len(), canvas.width / canvas.height, None),
            captions: captions.collect(),
        }),
        is_look: false,
        is_run: true,
        is_blurred: false,
    });
    let drawn = drawn.await.map_err(couldnt_draw)?;
    let last = frames.last().copied().unwrap_or(start);
    let is_cut = last < start + length - 1;
    let ends = match is_cut {
        true => format!(" The edit ends at frame {last}."),
        false => String::new(),
    };
    let text = format!(
        "Frames {start} to {last} of the edit (revision {}), every frame, as one contact sheet read left to right, top to bottom, drawn as the export draws them.{ends} {}",
        call.view.revision,
        verdict(&drawn, canvas)
    );
    Ok(with_pictures(text, drawn))
}

fn verdict(drawn: &FramesDrawn, canvas: &Canvas) -> String {
    let size = format!("{}×{}", canvas.width, canvas.height);
    let shakes = drawn.shakes.iter().take(MOST_FINDINGS);
    let slivers = drawn.slivers.iter().take(MOST_FINDINGS);
    let findings: Vec<_> = shakes
        .map(|shake| about_shake(shake, canvas.fps))
        .chain(slivers.map(|sliver| about_sliver(sliver, canvas.fps)))
        .collect();
    match findings.is_empty() {
        true => format!(
            "Measured at {size}: no text shaking by a pixel and no 1 px line along the frame's edges."
        ),
        false => format!("Measured at {size}: {}", findings.join(" ")),
    }
}

fn seconds(frame: i64, fps: f64) -> String {
    format!("{} s", to_fixed(frame as f64 / fps, 2))
}

pub(super) fn about_shake(shake: &Shake, fps: f64) -> String {
    let [x, y, width, height] = shake.area;
    format!(
        "Shaking by a pixel at f {} to f {} ({}): the picture at x {x} to {}, y {y} to {} moves 1 px {} and straight back while it otherwise holds still, which reads as text vibrating. Usually a move whose last fraction of a pixel lands on text. End the move exactly on its value (or round it to whole pixels) once it is under a pixel away.",
        shake.frame,
        shake.back,
        seconds(shake.frame, fps),
        x + width,
        y + height,
        if shake.is_up { "up" } else { "down" },
    )
}

pub(super) fn about_sliver(sliver: &Sliver, fps: f64) -> String {
    let Sliver { edge, start, end } = sliver;
    format!(
        "A 1 px line along the {edge} edge from f {start} to f {end} ({} to {}): the outermost pixels differ from the picture right inside them, like a full-screen layer stopping a fraction of a pixel short and showing what is under it. Make the layer cover the frame past that edge (a few px of bleed) or end its move on a whole pixel.",
        seconds(*start, fps),
        seconds(end + 1, fps),
    )
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField;

    use super::*;

    fn arguments(value: Value) -> Arguments {
        value.as_object().cloned().unwrap()
    }

    #[test]
    fn frames_are_whole_and_few() {
        let given = |value: Value| frames_given(&arguments(json!({ "frames": value })));
        assert_eq!(given(json!([0, 5.0])).unwrap(), [0, 5]);
        for wrong in [
            json!([]),
            json!([1.5]),
            json!([-1]),
            json!("1"),
            json!(vec![0; 13]),
        ] {
            assert!(given(wrong.clone()).is_err(), "{wrong}");
        }
        assert!(frames_given(&Arguments::new()).is_err());
    }

    #[test]
    fn only_one_frame_is_drawn_larger_than_the_model_sees() {
        let canvas = json!({ "width": 3840, "height": 2160, "fps": 30 });
        let canvas = Canvas::from_value(canvas).unwrap();
        let full = arguments(json!({ "scale": 1 }));
        assert_eq!(scale_of(&canvas, 1, &full, false), 1.0);
        assert_eq!(scale_of(&canvas, 2, &full, false), 0.2);
        assert_eq!(scale_of(&canvas, 1, &full, true), 360.0 / 3840.0);
        assert_eq!(size_of(&canvas, 768.0), (768, 432));
    }
}
