//! `subtitles_export`: the captions and subtitles as a file in the project.

use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::json::{number, to_text};
use uncut_compat::text::trim;
use uncut_core::captions::{SPOKEN, checked_language};
use uncut_core::plan::Desk;
use uncut_core::subtitles::{SubtitleFormat, cues_in, time_text};
use uncut_protocol::{ExportSubtitlesFile, SaveSubtitles, call as ask};

use super::arguments::{check_flag, given, is_on, text};
use super::{Arguments, Call, ToolAnswer};
use crate::js::patterns;
use crate::permissions::paths::{RealDisk, expand_home, inside, is_owned, real};
use crate::posix;

const CUES_SHOWN: usize = 5;
const NOTE: &str = "Cue times are the edit's (after cuts), from the captions' cards and Subtitles tracks; the video export can also write this file next to the video or add a soft subtitle track.";

patterns! {
    HAS_ENDING = r"\.[^./]+$";
}

pub async fn export(call: Call) -> ToolAnswer {
    let folder = call.view.folder.to_string_lossy().into_owned();
    let home = call.caller.home();
    let project = &call.view.project;
    let (path, format) = match target(&call.arguments, &project.name, &folder, &home) {
        Ok(target) => target,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let real_folder = real(&folder, &folder, &home, &RealDisk);
    let real_path = real(&path, &folder, &home, &RealDisk);
    let is_inside = real_path != real_folder && inside(&real_path, &real_folder);
    if !is_inside || is_owned(&real_path, &real_folder) {
        return ToolAnswer::refused(format!(
            "subtitles_export saves inside the project folder only ({folder}). Pass a path in it, or leave path out; the user can save the subtitles anywhere from the Export dialog (Subtitles only)."
        ));
    }
    let language = match language(&call.arguments) {
        Ok(language) => language,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    let asked = SaveSubtitles {
        output: real_path,
        overwrite: Some(is_on(&call.arguments, "overwrite")),
        language: language.clone(),
    };
    let saved = match ask::<ExportSubtitlesFile>(&call.caller.hosts().client, asked).await {
        Ok(saved) => saved,
        Err(refusal) => {
            let mut answer = json!({ "refused": refusal.message });
            if refusal.reason == "exists" {
                answer["note"] = "Pass overwrite: true to replace it, or another path.".into();
            }
            return ToolAnswer::refused_with(&answer);
        }
    };
    let fps = project.canvas.fps;
    let cues = cues_in(&Desk::new(Arc::clone(project)), language.as_deref());
    let first = cues.iter().take(CUES_SHOWN).map(|cue| {
        let time = |frame| time_text(frame, fps, format);
        json!({
            "from": number(cue.from),
            "to": number(cue.to),
            "time": format!("{} --> {}", time(cue.from), time(cue.to)),
            "text": cue.text,
        })
    });
    ToolAnswer::value(&json!({
        "path": path,
        "format": format.ending(),
        "cues": saved.cues,
        "first": first.collect::<Vec<_>>(),
        "note": NOTE,
    }))
}

/// As an export asks for it. None is the one in the picture.
fn language(arguments: &Arguments) -> Result<Option<String>, String> {
    match text(arguments, "language") {
        None => Ok(None),
        Some(SPOKEN) => Ok(Some(SPOKEN.to_string())),
        Some(language) => checked_language(language).map(|known| Some(known.code.to_string())),
    }
}

/// Where the file goes and what is in it.
fn target(
    arguments: &Arguments,
    project: &str,
    folder: &str,
    home: &str,
) -> Result<(String, SubtitleFormat), String> {
    let asked = given(arguments, "format");
    let format = match asked.map(Value::as_str) {
        None => None,
        Some(Some("srt")) => Some(SubtitleFormat::Srt),
        Some(Some("vtt")) => Some(SubtitleFormat::Vtt),
        Some(_) => return Err("format must be \"srt\" or \"vtt\".".into()),
    };
    let path = given(arguments, "path");
    let is_named = |path: &Value| path.as_str().is_some_and(|path| !trim(path).is_empty());
    if path.is_some_and(|path| !is_named(path)) {
        return Err("path must be an absolute path to a .srt or .vtt file.".into());
    }
    check_flag(arguments, "overwrite")?;
    let Some(named) = text(arguments, "path") else {
        let format = format.unwrap_or(SubtitleFormat::Srt);
        let name = project.replace(['/', ':', '\\'], "-");
        let name = match trim(&name) {
            "" => "Subtitles",
            name => name,
        };
        let file = format!("{name}.{}", format.ending());
        return Ok((posix::join(folder, &file), format));
    };
    let path = expand_home(named, home);
    if !path.starts_with('/') {
        return Err(format!(
            "\"{named}\" isn't an absolute path. Pass the full path, like /Users/you/Movies/talk.srt."
        ));
    }
    let by_name = SubtitleFormat::of_name(&path);
    if by_name.is_none() && HAS_ENDING.is_match(posix::basename(&path)) {
        return Err("path must end in .srt or .vtt.".into());
    }
    if let (Some(by_name), Some(asked)) = (by_name, asked)
        && Some(by_name) != format
    {
        return Err(format!(
            "path ends in .{} but format is {}: pass one or make them agree.",
            by_name.ending(),
            to_text(asked)
        ));
    }
    let chosen = by_name.or(format).unwrap_or(SubtitleFormat::Srt);
    Ok(match by_name {
        Some(_) => (path, chosen),
        None => (format!("{path}.{}", chosen.ending()), chosen),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target_of(arguments: Value) -> Result<String, String> {
        let arguments = arguments.as_object().unwrap();
        target(arguments, "A/B: cut", "/p/a.uncut", "/home/me").map(|(path, _)| path)
    }

    #[test]
    fn the_file_is_named_after_the_project_or_as_asked() {
        assert_eq!(target_of(json!({})).unwrap(), "/p/a.uncut/A-B- cut.srt");
        let vtt = json!({ "path": "~/talk", "format": "vtt" });
        assert_eq!(target_of(vtt).unwrap(), "/home/me/talk.vtt");
        for wrong in [
            json!({ "path": "talk.srt" }),
            json!({ "path": "/talk.txt" }),
            json!({ "path": "/talk.srt", "format": "vtt" }),
            json!({ "path": " " }),
            json!({ "format": "ass" }),
            json!({ "overwrite": 1 }),
        ] {
            assert!(target_of(wrong.clone()).is_err(), "{wrong}");
        }
    }
}
