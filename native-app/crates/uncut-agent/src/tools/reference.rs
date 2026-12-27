//! `reference_frames`: a look at a file that isn't in the project, to learn its style. The agent
//! gets to see it, so the rules for its own Read count here too.

use std::fs;
use std::path::Path;

use uncut_compat::number::to_fixed;
use uncut_compat::text::trim;
use uncut_protocol::LogoSlot;

use super::arguments::{given, text, whole};
use super::frames::NOT_HERE;
use super::import_plan::Place;
use super::sheets::{MOST_CELLS, clock, grid_of};
use super::{Call, ToolAnswer, ToolPart};
use crate::hosts::{FileFrames, FileInfo, FileKind, FrameRenderer, Picture, Sheet};
use crate::permissions::paths::expand_home;
use crate::posix;

const USUAL_FRAMES: i64 = 16;
const LARGEST_PICTURE: u64 = 5 * 1024 * 1024;
const GRAMMAR_OF_PICTURE: &str =
    "Read its grammar (palette, type, layout, grain), not its content.";

/// A file that the agent may see.
struct Reference {
    /// Without links.
    real: String,
    /// What people call it.
    name: String,
}

pub async fn look(call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().frames.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let looked = look_at(&call, &*host).await;
    looked.unwrap_or_else(ToolAnswer::refused)
}

async fn look_at(call: &Call, host: &dyn FrameRenderer) -> Result<ToolAnswer, String> {
    let named = text(&call.arguments, "path").filter(|path| !trim(path).is_empty());
    let named = named.ok_or("path is the reference file's absolute path.")?;
    let place = Place::of(call).await;
    let path = posix::resolve(&place.project, &expand_home(named, &place.home));
    if let Some(refusal) = call.caller.why_not_read(&path).await {
        return Err(refusal);
    }
    let reference = Reference {
        real: place.real(&path),
        name: posix::basename(&path).to_string(),
    };
    let count = given(&call.arguments, "count").and_then(whole);
    let count = count.filter(|count| (1..=MOST_CELLS).contains(count));
    if ending_of(&reference.real) == "svg" {
        return drawing(host, &reference).await;
    }
    let name = &reference.name;
    let info = host.look_at(reference.real.clone().into()).await;
    let info = info.map_err(|refusal| format!("Couldn't read {name}: {}.", refusal.message))?;
    match info.kind {
        FileKind::Sound => Err(format!(
            "{name} is a sound file, with no picture to read a style from."
        )),
        FileKind::Picture => {
            let size = info.size;
            let read = tokio::task::spawn_blocking(move || picture(&reference, size));
            read.await
                .unwrap_or_else(|_| Err("The picture couldn't be read.".into()))
        }
        FileKind::Video => video(host, &reference, &info, count.unwrap_or(USUAL_FRAMES)).await,
    }
}

pub(super) fn ending_of(path: &str) -> String {
    let ending = Path::new(path).extension().unwrap_or_default();
    ending.to_string_lossy().to_lowercase()
}

fn answer(text: String, picture: Picture) -> ToolAnswer {
    ToolAnswer {
        parts: vec![ToolPart::Text(text), ToolPart::Picture(picture)],
        is_error: false,
    }
}

fn size_text(size: Option<(u32, u32)>) -> String {
    match size {
        Some((width, height)) => format!("{width}×{height}"),
        None => "?×?".to_string(),
    }
}

async fn drawing(host: &dyn FrameRenderer, asked: &Reference) -> Result<ToolAnswer, String> {
    let Reference { real, name } = asked;
    let drawn = host.draw_logo(real.clone().into(), LogoSlot::Mark).await;
    let drawn = drawn.map_err(|refusal| format!("Couldn't draw {name}: {}.", refusal.message))?;
    let text = format!(
        "The reference {name} (an SVG, drawn as a PNG on grey). Read its grammar (palette, type, layout), not its content."
    );
    Ok(answer(text, drawn))
}

fn picture(asked: &Reference, size: Option<(u32, u32)>) -> Result<ToolAnswer, String> {
    let Reference { real, name } = asked;
    let cant = |why: &str| format!("{name} is a picture Uncut can't hand over ({why}).");
    let kind = match ending_of(real).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        _ => return Err(cant("not PNG, JPEG, WebP or GIF")),
    };
    let length = fs::metadata(real).map(|found| found.len());
    if length.is_ok_and(|length| length > LARGEST_PICTURE) {
        return Err(cant("over 5 MB"));
    }
    let bytes = fs::read(real).map_err(|_| cant("it couldn't be read"))?;
    let text = format!(
        "The reference {name}, {}. {GRAMMAR_OF_PICTURE}",
        size_text(size)
    );
    Ok(answer(text, Picture { kind, bytes }))
}

async fn video(
    host: &dyn FrameRenderer,
    asked: &Reference,
    info: &FileInfo,
    count: i64,
) -> Result<ToolAnswer, String> {
    let Reference { real, name } = asked;
    let seconds = info.seconds.filter(|seconds| *seconds > 0.0);
    let seconds = seconds.ok_or_else(|| format!("{name} has no known length."))?;
    let moment = |place: i64| (place as f64 + 0.5) / count as f64 * seconds;
    let times: Vec<_> = (0..count).map(moment).collect();
    let clocks: Vec<_> = times.iter().map(|time| clock(*time)).collect();
    let aspect = info.size.map_or(16.0 / 9.0, |(width, height)| {
        f64::from(width) / f64::from(height)
    });
    let grid = grid_of(times.len(), aspect, None);
    let captions = clocks.iter().enumerate();
    let captions = captions.map(|(place, time)| format!("{}   {time}", place + 1));
    let drawn = host.draw_file(FileFrames {
        file: real.clone().into(),
        size: info.size.unwrap_or(grid.cell),
        seconds: times,
        sheet: Sheet {
            captions: captions.collect(),
            grid,
        },
    });
    let drawn = drawn.await;
    let drawn = drawn.map_err(|refusal| format!("Couldn't make the sheet: {}", refusal.message))?;
    let text = format!(
        "The reference {name}: {} s, {}, {count} frames spread evenly (cell n at {}). Read its grammar (palette as hex, type, shot lengths, transitions, camera, grain), never its content; then brand_write the style.",
        to_fixed(seconds, 1),
        size_text(info.size),
        clocks.join(", ")
    );
    Ok(answer(text, drawn))
}
