use std::collections::HashSet;

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_core::subtitles::{
    Cue, LANGUAGES, SubtitleFormat, TimedText, cues_of, decode, is_subtitle_track, language_tag,
    read_subtitles, without_overlaps, write_subtitles,
};

use super::show;
use crate::plans::{self, Gesture, Planner};

pub const ANSWERS: &[(&str, Planner)] = &[
    ("captions.cues", cues),
    ("captions.readFile", |g| {
        let bytes = BASE64.decode(g.text("bytes")?)?;
        Ok(match read_subtitles(&decode(&bytes), g.text("name")?) {
            Ok(read) => json!({
                "cues": read.cues.iter().map(describe_timed).collect::<Value>(),
                "format": read.format.ending(),
                "skipped": read.skipped,
            }),
            Err(problem) => json!({ "problem": problem }),
        })
    }),
    ("captions.importFiles", import_files),
    ("captions.fileNames", |g| {
        let (codes, names) = (g.ids("codes")?, g.ids("names")?);
        let tags = codes.iter().map(|code| language_tag(Some(code)));
        let formats = names
            .iter()
            .map(|name| SubtitleFormat::of_name(name).map(SubtitleFormat::ending));
        let offered = LANGUAGES.iter().map(
            |language| json!({ "code": language.code, "tag": language.tag, "name": language.name }),
        );
        Ok(json!({
            "tags": tags.collect::<Vec<_>>(),
            "formats": formats.collect::<Vec<_>>(),
            "offered": offered.collect::<Value>(),
        }))
    }),
];

fn cues(g: &Gesture) -> Result<Value> {
    let cues = cues_of(&g.desk);
    let project = g.desk.project();
    let fps = project.canvas.fps;
    let tracks = project.tracks.iter().map(|track| is_subtitle_track(track));
    let shown = |cues: &[Cue]| -> Value {
        let cues = cues
            .iter()
            .map(|cue| json!({ "from": number(cue.from), "to": number(cue.to), "text": cue.text }));
        cues.collect()
    };
    Ok(json!({
        "cues": shown(&cues),
        "track": shown(&without_overlaps(&cues)),
        "srt": write_subtitles(&cues, fps, SubtitleFormat::Srt),
        "vtt": write_subtitles(&cues, fps, SubtitleFormat::Vtt),
        "subtitleTracks": tracks.collect::<Vec<_>>(),
    }))
}

fn describe_timed(cue: &TimedText) -> Value {
    json!({ "start": number(cue.start), "end": number(cue.end), "text": cue.text })
}

fn import_files(g: &Gesture) -> Result<Value> {
    let mut taken = HashSet::new();
    let files = g.input["files"].as_array().context("files is a list")?;
    let imported = files.iter().map(|file| {
        let cues = timed(&file["cues"])?;
        let imported = g
            .desk
            .import_subtitles(&cues, plans::text(file, "name")?, &mut taken);
        show(g, imported, |imported| {
            let fields = json!({
                "trackId": imported.track,
                "cues": imported.cues,
                "clipped": imported.clipped,
                "joined": imported.joined,
            });
            (imported.plan, fields)
        })
    });
    imported.collect()
}

fn timed(cues: &Value) -> Result<Vec<TimedText>> {
    let cues = cues.as_array().context("cues is a list")?.iter();
    cues.map(|cue| {
        Ok(TimedText {
            start: plans::number(cue, "start")?,
            end: plans::number(cue, "end")?,
            text: plans::text(cue, "text")?.to_owned(),
        })
    })
    .collect()
}
