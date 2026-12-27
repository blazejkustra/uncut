//! `contact_sheet`: many frames of a media or of the edit in one picture.

use serde_json::{Value, json};
use uncut_core::Layout;
use uncut_model::{Frame, Media, MediaKind};

use super::arguments::{given, text, whole};
use super::frames::{NOT_HERE, captions, cell_lines, with_pictures};
use super::sheets::{MOST_CELLS, USUAL_CELLS, clock, columns_note, frames_of, grid_of};
use super::spoken::media_in;
use super::{Arguments, Call, ToolAnswer};
use crate::hosts::{Edit, FileFrames, FrameRenderer, FramesAsked, FramesDrawn, Grid, Sheet, Shots};
use crate::posix;

const NO_ANALYSIS: &str = "This build of Uncut can't analyse media.";

struct Asked<'a> {
    media: Option<&'a str>,
    is_shots: bool,
    every: Option<i64>,
    columns: Option<i64>,
    most: Option<i64>,
    range: Option<(i64, i64)>,
}

/// The shot a cell stands for, [start, end) in frames of the media.
struct Shot {
    start: i64,
    end: i64,
}

struct Cells {
    frames: Vec<i64>,
    /// One for each frame, when the frames stand for shots.
    shots: Vec<Shot>,
    note: Option<String>,
}

pub async fn draw(call: Call) -> ToolAnswer {
    let Some(host) = call.caller.hosts().frames.clone() else {
        return ToolAnswer::refused(NOT_HERE);
    };
    let asked = match read(&call.arguments) {
        Ok(asked) => asked,
        Err(why) => return ToolAnswer::refused(why),
    };
    let drawn = match asked.media {
        Some(id) => of_media(&call, &asked, id, &*host).await,
        None => of_edit(&call, &asked, &*host).await,
    };
    drawn.unwrap_or_else(ToolAnswer::refused)
}

fn read(arguments: &Arguments) -> Result<Asked<'_>, String> {
    let is_shots = match given(arguments, "at").map(Value::as_str) {
        None | Some(Some("every")) => false,
        Some(Some("shots")) => true,
        Some(_) => return Err(r#"at must be "every" or "shots"."#.into()),
    };
    let media = text(arguments, "media");
    if is_shots && media.is_none() {
        return Err(r#"at "shots" needs media: the shots of a media file (one frame per shot). For the edit, use every or max."#.into());
    }
    if is_shots && given(arguments, "every").is_some() {
        return Err(r#"every goes with at "every"; at "shots" shows one frame per shot (max caps how many)."#.into());
    }
    let within = |name: &str, most: i64, refusal: &str| match given(arguments, name) {
        None => Ok(None),
        Some(value) => match whole(value).filter(|number| (1..=most).contains(number)) {
            Some(number) => Ok(Some(number)),
            None => Err(refusal.to_string()),
        },
    };
    let every = within(
        "every",
        i64::MAX,
        "every must be a whole number of frames, at least 1.",
    )?;
    let columns = within("columns", 10, "columns must be 1 to 10.")?;
    let most = within(
        "max",
        MOST_CELLS,
        &format!("max must be 1 to {MOST_CELLS}."),
    )?;
    let range = match given(arguments, "range") {
        None => None,
        Some(range) => {
            let at = |name: &str| range.get(name).and_then(whole);
            let range = at("start").filter(|start| *start >= 0).zip(at("end"));
            Some(range.ok_or("range must be { start, end } in whole frames (start from 0).")?)
        }
    };
    if media.is_none() && given(arguments, "media").is_some() {
        return Err("media must be a media id.".into());
    }
    Ok(Asked {
        media,
        is_shots,
        every,
        columns,
        most,
        range,
    })
}

impl Asked<'_> {
    fn limit(&self) -> i64 {
        let usual = match self.every {
            Some(_) => MOST_CELLS,
            None => USUAL_CELLS,
        };
        self.most.unwrap_or(usual)
    }

    fn within(&self, length: i64) -> (i64, i64) {
        let (start, end) = self.range.unwrap_or((0, length));
        (start, end.min(length))
    }
}

fn joined(notes: impl IntoIterator<Item = Option<String>>) -> String {
    let notes: Vec<_> = notes.into_iter().flatten().collect();
    match notes.is_empty() {
        true => String::new(),
        false => format!(" {}", notes.join(" ")),
    }
}

fn couldnt_make(refusal: uncut_protocol::Refusal) -> String {
    format!("Couldn't make the contact sheet: {}", refusal.message)
}

async fn of_edit(
    call: &Call,
    asked: &Asked<'_>,
    host: &dyn FrameRenderer,
) -> Result<ToolAnswer, String> {
    let project = &call.view.project;
    let canvas = &project.canvas;
    if project.tracks.iter().all(|track| track.items.is_empty()) {
        return Err("The timeline is empty: there's nothing to sample yet. Pass media to look at a media file.".into());
    }
    let length = Layout::new(&project.tracks).duration as i64;
    let (start, end) = asked.within(length);
    if start >= length {
        return Err(format!(
            "The edit is {length} frames long; the range starts after its end."
        ));
    }
    let frames = frames_of(start, end, asked.every, asked.limit())?;
    let grid = grid_of(frames.len(), canvas.width / canvas.height, asked.columns);
    let drawn = host.draw(FramesAsked {
        edit: Edit::of(&call.view),
        frames: frames.iter().map(|frame| *frame as Frame).collect(),
        size: grid.cell,
        sheet: Some(Sheet {
            grid: grid.clone(),
            captions: captions(&frames, canvas.fps),
        }),
        is_look: false,
        is_run: false,
        is_blurred: false,
    });
    let drawn = drawn.await.map_err(couldnt_make)?;
    let text = format!(
        "Contact sheet of the edit (revision {}), {}, drawn as the export draws them, read left to right, top to bottom.{}\n{}",
        call.view.revision,
        shape(&grid, frames.len()),
        joined([columns_note(asked.columns, &grid)]),
        cell_lines(&frames, canvas.fps).join("\n")
    );
    Ok(with_pictures(text, drawn))
}

fn shape(grid: &Grid, cells: usize) -> String {
    let (width, height) = grid.size;
    format!(
        "{cells} cells in {} columns, {width}×{height}",
        grid.columns
    )
}

async fn of_media(
    call: &Call,
    asked: &Asked<'_>,
    id: &str,
    host: &dyn FrameRenderer,
) -> Result<ToolAnswer, String> {
    let project = &call.view.project;
    let fps = project.canvas.fps;
    let media = media_in(project, id)?;
    let length = length_of(media)?;
    let cells = if asked.is_shots {
        match shots_of(call, asked, media, length).await? {
            Looked::Cells(cells) => cells,
            Looked::NotYet(answer) => return Ok(answer),
        }
    } else {
        let (start, end) = asked.within(length);
        if start >= length && asked.range.is_some() {
            return Err(starts_late(media, length));
        }
        Cells {
            frames: frames_of(start, end, asked.every, asked.limit())?,
            shots: Vec::new(),
            note: None,
        }
    };
    let size = shown_size(media);
    let aspect = size.map_or(16.0 / 9.0, |(width, height)| {
        f64::from(width) / f64::from(height)
    });
    let grid = grid_of(cells.frames.len(), aspect, asked.columns);
    let folder = call.view.folder.to_string_lossy();
    let picture = host.draw_file(FileFrames {
        file: posix::resolve(&folder, &media.path).into(),
        size: size.unwrap_or(grid.cell),
        seconds: cells.frames.iter().map(|it| *it as f64 / fps).collect(),
        sheet: Sheet {
            grid: grid.clone(),
            captions: captions(&cells.frames, fps),
        },
    });
    let picture = picture.await.map_err(couldnt_make)?;
    let mut lines = cell_lines(&cells.frames, fps);
    for (line, shot) in lines.iter_mut().zip(&cells.shots) {
        let Shot { start, end } = shot;
        let time = |frame: &i64| clock(*frame as f64 / fps);
        *line += &format!(
            ", shot frames {start}–{end} ({}–{})",
            time(start),
            time(end)
        );
    }
    let text = format!(
        "Contact sheet of {} ({}), {}, read left to right, top to bottom. Frames are project frames of the media (use them as in; {fps} per second), times are media time; each cell is the frame the preview and export show there.{}\n{}",
        media.id,
        media.name,
        shape(&grid, cells.frames.len()),
        joined([cells.note, columns_note(asked.columns, &grid)]),
        lines.join("\n")
    );
    let drawn = FramesDrawn {
        pictures: vec![picture],
        ..FramesDrawn::default()
    };
    Ok(with_pictures(text, drawn))
}

fn length_of(media: &Media) -> Result<i64, String> {
    let id = &media.id;
    let what = match media.kind {
        MediaKind::Video => None,
        MediaKind::Audio => Some("a sound file, with no picture"),
        _ => Some("a still image; render_frames or the preview shows it"),
    };
    if let Some(what) = what {
        return Err(format!("{id} is {what}. contact_sheet takes video."));
    }
    let length = media.probe.as_ref().and_then(|probe| probe.frames);
    let length = length.unwrap_or_default() as i64;
    match length > 0 {
        true => Ok(length),
        false => Err(format!("{id} has no known length, so it can't be sampled.")),
    }
}

fn shown_size(media: &Media) -> Option<(u32, u32)> {
    let probe = media.probe.as_ref()?;
    let (width, height) = probe.width.zip(probe.height)?;
    (width >= 1.0 && height >= 1.0).then_some((width as u32, height as u32))
}

fn starts_late(media: &Media, length: i64) -> String {
    format!(
        "{} is {length} frames long; the range starts after its end.",
        media.id
    )
}

enum Looked {
    Cells(Cells),
    NotYet(ToolAnswer),
}

async fn shots_of(
    call: &Call,
    asked: &Asked<'_>,
    media: &Media,
    length: i64,
) -> Result<Looked, String> {
    let id = &media.id;
    let (start, end) = asked.within(length);
    if start >= length {
        return Err(starts_late(media, length));
    }
    if start >= end {
        return Err(format!("The range is empty ({start} to {end})."));
    }
    let analyzer = call.caller.hosts().analyzer.clone().ok_or(NO_ANALYSIS)?;
    let found = analyzer.shots(Edit::of(&call.view), id.clone());
    let couldnt_find = |why: &str| format!("Couldn't find the shots of {id}: {why}");
    let shots = match found.await {
        Ok(Shots::Found(shots)) => shots,
        Ok(Shots::NoPicture) => return Err(format!("ffmpeg found no picture in {id}.")),
        Ok(Shots::Failed(why)) => return Err(couldnt_find(&why)),
        Ok(Shots::NotYet { state, waited }) => {
            let doing = match state["state"] == "queued" {
                true => "waiting",
                false => "running",
            };
            return Ok(Looked::NotYet(ToolAnswer::value(&json!({
                "media": id,
                "video": state,
                "note": format!("Finding the shots needs the video analysis, which is still {doing} after {waited} s. Call contact_sheet again with the same arguments; it joins the running job."),
            }))));
        }
        Err(refusal) => return Err(couldnt_find(&refusal.message)),
    };
    let range = asked.range.map(|_| (start, end));
    let fps = call.view.project.canvas.fps;
    let cells = cells_of(&shots, fps, length, range, asked.limit());
    if cells.frames.is_empty() {
        return Err(format!("No shot of {id} overlaps frames {start}–{end}."));
    }
    Ok(Looked::Cells(cells))
}

/// One frame for each shot, from its middle.
fn cells_of(
    shots: &[(f64, f64)],
    fps: f64,
    length: i64,
    range: Option<(i64, i64)>,
    most: i64,
) -> Cells {
    let frame = |seconds: f64| ((seconds * fps - 1e-6).ceil() as i64).clamp(0, length);
    let found = shots.iter().map(|(start, end)| {
        let start = frame(*start);
        Shot {
            start,
            end: frame(*end).max(start + 1).min(length),
        }
    });
    let is_asked = |shot: &Shot| {
        let is_inside = |(start, end)| shot.start < end && shot.end > start;
        shot.end > shot.start && range.is_none_or(is_inside)
    };
    let mut shots: Vec<_> = found.filter(is_asked).collect();
    let total = shots.len();
    let most = usize::try_from(most).unwrap_or(1);
    if total > most {
        let picked: Vec<_> = (0..most).map(|place| place * total / most).collect();
        let mut place = 0;
        shots.retain(|_| {
            place += 1;
            picked.contains(&(place - 1))
        });
    }
    let middle = |shot: &Shot| ((shot.start + shot.end - 1) / 2).min(length - 1);
    Cells {
        frames: shots.iter().map(middle).collect(),
        note: Some(shots_note(total, shots.len(), range.is_some())),
        shots,
    }
}

fn shots_note(total: usize, shown: usize, is_range: bool) -> String {
    let plural = if total == 1 { "" } else { "s" };
    let place = if is_range { " in the range" } else { "" };
    let some = match total > shown {
        true => format!(", {shown} of them shown (spread evenly; pass a range or max for others)"),
        false => String::new(),
    };
    let whole = match is_range {
        true => {
            " A shot that only overlaps the range is shown whole, so its middle frame can lie outside the range."
        }
        false => "",
    };
    format!(
        "{total} shot{plural}{place}{some}; each cell is the middle frame of its shot, and its line says the shot's frames [start, end).{whole}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(value: Value) -> String {
        let arguments = value.as_object().unwrap();
        read(arguments).err().unwrap()
    }

    #[test]
    fn wrong_arguments_are_refused_before_anything_is_drawn() {
        assert!(refusal(json!({ "at": "beats" })).starts_with("at must be"));
        assert!(refusal(json!({ "at": "shots" })).starts_with("at \"shots\" needs media"));
        let both = json!({ "at": "shots", "media": "m", "every": 2 });
        assert!(refusal(both).starts_with("every goes with"));
        assert!(refusal(json!({ "every": 0 })).starts_with("every must be"));
        assert!(refusal(json!({ "columns": 11 })).starts_with("columns must"));
        assert_eq!(refusal(json!({ "max": 61 })), "max must be 1 to 60.");
        assert!(refusal(json!({ "range": { "start": -1, "end": 4 } })).starts_with("range must"));
        assert_eq!(refusal(json!({ "media": 4 })), "media must be a media id.");
    }

    #[test]
    fn a_shot_is_shown_by_its_middle_frame() {
        let shots = [(0.0, 1.0), (1.0, 3.0), (3.0, 3.01), (5.0, 9.0)];
        let cells = cells_of(&shots, 10.0, 50, None, 60);
        assert_eq!(cells.frames, [4, 19, 30]);
        let some = cells_of(&shots, 10.0, 50, None, 2);
        assert_eq!(some.frames, [4, 19]);
        assert!(some.note.unwrap().starts_with("3 shots, 2 of them shown"));
        let near = cells_of(&shots, 10.0, 50, Some((12, 13)), 60);
        assert_eq!(near.frames, [19]);
        assert!(near.note.unwrap().starts_with("1 shot in the range; each"));
    }
}
