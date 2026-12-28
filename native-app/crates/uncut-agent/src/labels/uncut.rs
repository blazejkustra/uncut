//! Uncut's own tools.

use uncut_compat::number;
use uncut_core::subtitles::language_named;

use super::{Input, clip};
use crate::js::{head, patterns_in_any_case};
use crate::tools::takes_project;

patterns_in_any_case! {
    PROJECT_ENDING = r"\.uncut$";
}

pub(super) fn label(tool: &str, input: Input<'_>) -> Option<String> {
    Some(match (tool, input.words("project")) {
        ("copy_remove", name) => format!("Removed the copy {}", name.unwrap_or_default()),
        (tool, Some(name)) if takes_project(tool) => format!("{} in {name}", of_tool(tool, input)?),
        _ => of_tool(tool, input)?,
    })
}

fn of_tool(tool: &str, input: Input<'_>) -> Option<String> {
    let summary_or = |other: &str| input.words("summary").unwrap_or(other).to_string();
    Some(match tool {
        "project_peek" => format!("Looked at {}", other_project(input)),
        "project_read" => "Read the timeline".into(),
        "project_undo" => "Took back its last edit".into(),
        "project_redo" => "Put back its edit".into(),
        "export_status" => "Checked the export".into(),
        "timeline_edit" if input.is_on("dryRun") => match input.words("summary") {
            Some(summary) => format!("Planned {}", with_small_first(summary)),
            None => "Planned an edit".into(),
        },
        "timeline_edit" => summary_or("Edited the timeline"),
        "format_change" => match (format(input), input.text("where")) {
            (Some(format), Some("copy")) => format!("Made a {format} copy"),
            (Some(format), _) => format!("Made the film {format}"),
            _ => "Changed the film's format".into(),
        },
        "modules_list" => match input.text("kind") {
            Some(kind) => format!("Checked the {kind} modules"),
            None => "Checked the installed modules".into(),
        },
        "render_frames" => frames(input),
        "media_import" => imported(input),
        "contact_sheet" => sheet(input),
        "media_analyze" => analysed(input),
        "media_rank" => ranked(input),
        "transcript_read" => transcript_read(input),
        "transcript_edit" => transcript_cut(input),
        "captions_make" => captions(input),
        "captions_translate" => translated(input),
        "subtitles_export" => subtitles(input),
        "timeline_export" => {
            let format = if input.text("format") == Some("edl") {
                "EDL"
            } else {
                "FCPXML"
            };
            let name = input.text("path").map(short_name);
            format!("Saved the timeline as {}", name.unwrap_or(format.into()))
        }
        "export_video" => match input.words("folder") {
            Some(folder) => {
                format!(
                    "Exported the video to {}",
                    short_name(folder.trim_end_matches('/'))
                )
            }
            None => "Exported the video".into(),
        },
        "graphic_write" => match (input.text("from"), input.text("name")) {
            (Some(from), _) => format!("Edited the graphic {}", graphic(from)),
            (None, Some(name)) => format!("Wrote the graphic {name}"),
            _ => "Wrote a graphic".into(),
        },
        "graphic_elements" => "Read the graphic's elements".into(),
        "graphic_element_edit" => summary_or("Edited the graphic's elements"),
        "shader_write" => match input.text("name") {
            Some(name) => format!("Wrote the shader effect {name}"),
            None => "Wrote a shader effect".into(),
        },
        "generate_media" => generated(input),
        "voice_list" => "Listed the voices".into(),
        "voice_clone" => match input.words("name") {
            Some(name) => format!("Cloned the voice {}", head(name, 60)),
            None => "Cloned a voice".into(),
        },
        "screen_record" => match input.text("source") {
            Some(source) => format!("Asked to record {}", head(source, 60)),
            None => "Asked to record the screen".into(),
        },
        "argent_boot" => match input.words("device") {
            Some(device) => format!("Asked to boot {}", head(device, 60)),
            None => "Looked for simulators to boot".into(),
        },
        "media_search" => match input.words("query") {
            Some(query) => format!("Searched the footage for \"{}\"", head(query, 60)),
            None => "Looked through other projects' media".into(),
        },
        "media_describe" => match input.text("media") {
            Some(media) => format!("Described {} for search", head(media, 60)),
            None => "Described footage for search".into(),
        },
        "project_check" => "Checked the video against the taste checks".into(),
        "measure" => match input.text("what") {
            Some("position") => "Measured the position".into(),
            Some("colour") if input.list("items").len() > 1 => "Compared the clips' colour".into(),
            Some("colour") => "Measured the colour".into(),
            _ => "Measured the sound mix".into(),
        },
        "library_search" => {
            let library = if input.text("kind") == Some("sfx") {
                "sound effects"
            } else {
                "music"
            };
            let query = input.text("query").map(|query| format!(" for \"{query}\""));
            format!(
                "Searched the {library} library{}",
                query.unwrap_or_default()
            )
        }
        "library_add" => match input.text("id") {
            Some(id) if id.starts_with("sfx:") => "Added a bundled sound effect".into(),
            _ => "Added a sound from the library".into(),
        },
        "ui_show" => shown(input),
        "ask_user" => match input.words("question") {
            Some(question) => format!("Asked: {}", head(question, 100)),
            None => "Asked a question".into(),
        },
        "brief_write" => "Wrote the brief".into(),
        "storyboard_propose" => match input.list("beats").len() {
            0 => "Proposed a storyboard".into(),
            1 => "Proposed a storyboard of 1 beat".into(),
            count => format!("Proposed a storyboard of {count} beats"),
        },
        "review_submit" => match input.list("fixes").len() {
            0 => "Asked the critic for a review".into(),
            1 => "Asked the critic to check 1 fix".into(),
            count => format!("Asked the critic to check {count} fixes"),
        },
        "plan_read" => "Read the plan".into(),
        "docs_read" => match input.words("topic") {
            Some(topic) => format!("Read the {} reference", clip(topic, 30)),
            None => "Read the reference".into(),
        },
        "skill_read" => match input.words("name") {
            Some(name) => format!("Read the skill {}", clip(name, 60)),
            None => "Read a skill".into(),
        },
        "brand_read" => match input.text("file") {
            Some(file) => format!("Read {} from the brand kit", short_name(file)),
            None => "Read the brand kit".into(),
        },
        "brand_write" => brand(input),
        "reference_frames" => match input.text("path") {
            Some(path) => format!("Looked over the reference {}", short_name(path)),
            None => "Looked over a reference".into(),
        },
        "beat_grid" => match input.list("snap").len() {
            0 => "Read the beat grid".into(),
            1 => "Put 1 moment on the beat".into(),
            count => format!("Put {count} moments on the beat"),
        },
        _ => return None,
    })
}

/// Where the present tense says more than the past one.
pub(super) fn doing(tool: &str, input: Input<'_>) -> Option<String> {
    let label = now(tool, input)?;
    let name = input.words("project").filter(|_| takes_project(tool));
    Some(match name {
        Some(name) => format!("{label} in {name}"),
        None => label,
    })
}

fn now(tool: &str, input: Input<'_>) -> Option<String> {
    Some(match tool {
        "timeline_edit" if !input.is_on("dryRun") => match input.words("summary") {
            Some(summary) => format!("Editing the timeline: {summary}"),
            None => "Editing the timeline".into(),
        },
        "format_change" => match (format(input), input.text("where")) {
            (Some(format), Some("copy")) => format!("Making a {format} copy"),
            (Some(format), _) => format!("Fitting the film to {format}"),
            _ => "Changing the film's format".into(),
        },
        "graphic_elements" => "Reading the graphic's elements".into(),
        "graphic_element_edit" => "Editing the graphic's elements".into(),
        "graphic_write" => match (input.text("from"), input.words("name")) {
            (Some(from), _) => format!("Editing graphic {}", graphic(from)),
            (None, Some(name)) => format!("Writing graphic {name}"),
            _ => "Writing a graphic".into(),
        },
        "shader_write" => match input.words("name") {
            Some(name) => format!("Writing shader effect {name}"),
            None => "Writing a shader effect".into(),
        },
        _ => return None,
    })
}

fn format(input: Input<'_>) -> Option<String> {
    crate::tools::format_of(input.0.as_object()?)
}

fn short_name(path: &str) -> String {
    let name = path.split('/').rfind(|part| !part.is_empty());
    name.unwrap_or(path).to_string()
}

fn graphic(source: &str) -> &str {
    source.strip_prefix("graphics/").unwrap_or(source)
}

fn number(value: f64) -> String {
    number::to_text(value)
}

fn with_small_first(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_lowercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

fn with_capital_first(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

fn other_project(input: Input<'_>) -> String {
    let Some(project) = input.text("project") else {
        return "another project".into();
    };
    let name = project.split('/').rfind(|part| !part.is_empty());
    PROJECT_ENDING
        .replace(name.unwrap_or("a project"), "")
        .into_owned()
}

fn range(input: Input<'_>) -> String {
    let range = input.inside("range");
    match (range.number("start"), range.number("end")) {
        (Some(start), Some(end)) => format!(" (frames {}–{})", number(start), number(end)),
        _ => String::new(),
    }
}

fn frames(input: Input<'_>) -> String {
    let run = input.inside("run");
    if let (Some(start), Some(count)) = (run.number("start"), run.number("count")) {
        let last = number(start + count - 1.0);
        return format!("Looked at frames {} to {last} in a row", number(start));
    }
    let frames = input
        .list("frames")
        .iter()
        .filter_map(serde_json::Value::as_f64);
    let frames: Vec<String> = frames.map(number).collect();
    match frames.len() {
        0 => "Looked at the edit".into(),
        1 => format!("Looked at frame {}", frames[0]),
        2..=4 => format!("Looked at frames {}", frames.join(", ")),
        count => format!(
            "Looked at frames {} and {} more",
            frames[..3].join(", "),
            count - 3
        ),
    }
}

fn imported(input: Input<'_>) -> String {
    let paths = match input.text("path") {
        Some(path) => vec![path],
        None => input.texts("paths"),
    };
    match paths[..] {
        [] => "Imported media".into(),
        [path] => format!("Imported {}", short_name(path)),
        _ => format!("Imported {} paths", paths.len()),
    }
}

fn sheet(input: Input<'_>) -> String {
    let span = range(input);
    match (input.text("at") == Some("shots"), input.text("media")) {
        (true, Some(media)) => format!("Looked over the shots of {media}{span}"),
        (true, None) => "Looked over the shots".into(),
        (false, Some(media)) => format!("Looked over {media}{span}"),
        (false, None) => format!("Looked over the edit{span}"),
    }
}

fn analysed(input: Input<'_>) -> String {
    let names = input.texts("analyzers");
    let Some(media) = input.text("media") else {
        return "Analysed media".into();
    };
    let are_all =
        |known: &[&str]| !names.is_empty() && names.iter().all(|name| known.contains(name));
    let what = if are_all(&["transcript", "transcription"]) {
        "Transcribed"
    } else if are_all(&["beats", "rhythm", "onsets", "tempo"]) {
        "Found the beats in"
    } else if are_all(&["silence"]) {
        "Found the silences in"
    } else if are_all(&["loudness"]) {
        "Measured the loudness of"
    } else if are_all(&["shots"]) {
        "Found the shots in"
    } else if are_all(&["stability"]) || are_all(&["motion"]) {
        "Measured the camera motion of"
    } else if names.is_empty() || are_all(&["loudness", "silence"]) {
        "Analysed the sound of"
    } else if are_all(&["video", "shots", "motion", "stability"]) {
        "Analysed the picture of"
    } else {
        "Analysed"
    };
    format!("{what} {media}")
}

fn ranked(input: Input<'_>) -> String {
    let takes = match input.text("media") {
        Some(media) => vec![media],
        None => input.texts("media"),
    };
    match (&takes[..], input.text("folder")) {
        ([], Some(folder)) => format!("Ranked the takes from {}", short_name(folder)),
        ([], None) => "Ranked the takes".into(),
        ([take], _) => format!("Scored the take {take}"),
        _ => format!("Ranked {} takes", takes.len()),
    }
}

fn transcript_read(input: Input<'_>) -> String {
    let media = input
        .text("media")
        .or_else(|| input.text("item"))
        .unwrap_or("the media");
    let more = input.number("from").is_some_and(|from| from > 0.0);
    let what = if more {
        "Read more of the transcript of"
    } else {
        "Read the transcript of"
    };
    format!("{what} {media}{}", range(input))
}

fn transcript_cut(input: Input<'_>) -> String {
    let mut parts = Vec::new();
    match input.list("remove").len() {
        0 => {}
        1 => parts.push("words".to_string()),
        count => parts.push(format!("{count} word ranges")),
    }
    if input.0.get("pauses").is_some() {
        let shortest = input.inside("pauses").number("min");
        let over = shortest.map(|shortest| format!("pauses over {} s", number(shortest)));
        parts.push(over.unwrap_or_else(|| "pauses".into()));
    }
    if input.is_on("fillers") {
        parts.push("fillers".into());
    }
    let what = match &parts[..] {
        [] => "words".into(),
        [part] => part.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    };
    let from = input.text("media").or_else(|| input.text("item"));
    let from = from.map(|from| format!(" from {from}")).unwrap_or_default();
    let verb = if input.is_on("dryRun") {
        "Planned cutting"
    } else {
        "Cut"
    };
    format!("{verb} {what}{from}")
}

fn captions(input: Input<'_>) -> String {
    let kind = match input.text("mode") {
        Some("word") => "word-by-word captions",
        Some("single") => "one-word captions",
        _ => "captions",
    };
    match input.text("media").or_else(|| input.text("item")) {
        Some(of) => format!("Made {kind} for {of}"),
        None => format!("Made {kind}"),
    }
}

fn translated(input: Input<'_>) -> String {
    let language = input.text("language").unwrap_or_default();
    let name = language_named(language).map_or(language, |language| language.name);
    match input.list("cards").len() {
        0 => format!("Read the captions to translate to {name}"),
        1 => format!("Translated a caption to {name}"),
        count => format!("Translated {count} captions to {name}"),
    }
}

fn subtitles(input: Input<'_>) -> String {
    if let Some(path) = input.text("path") {
        return format!("Saved the subtitles as {}", short_name(path));
    }
    let is_web = input.text("format") == Some("vtt");
    format!(
        "Saved the subtitles as {}",
        if is_web { "WebVTT" } else { "SRT" }
    )
}

fn generated(input: Input<'_>) -> String {
    let generator = input.text("generator").unwrap_or_default();
    let what = match (input.text("kind"), generator) {
        (_, "generate.elevenlabs.voiceover") => {
            return "Generated a voiceover with ElevenLabs".into();
        }
        (_, "generate.elevenlabs.music") => return "Generated music with ElevenLabs".into(),
        (_, "generate.reverb.voiceover") => return "Generated a voiceover on this Mac".into(),
        (Some("video"), _) => "a video",
        (Some("audio"), _) | (_, "generate.sound") => "a sound",
        (_, "generate.veo") => "a video",
        _ => "a picture",
    };
    let by = match generator {
        "generate.gpt-image" => " with GPT Image",
        "generate.veo" => " with Veo",
        "generate.sound" => " with ElevenLabs",
        "generate.svg" => " from SVG",
        _ => "",
    };
    format!("Generated {what}{by}")
}

fn shown(input: Input<'_>) -> String {
    let frame = input
        .number("frame")
        .map(|frame| format!("frame {}", number(frame)));
    let item = input.texts("select").first().map(|item| item.to_string());
    let places: Vec<String> = frame.into_iter().chain(item).collect();
    let mut parts = Vec::new();
    if !places.is_empty() {
        parts.push(format!("pointed at {}", places.join(" and ")));
    }
    match input.text("panel") {
        Some("agent") => parts.push("opened the Agent tab".into()),
        Some(panel) => parts.push(format!("opened the {} panel", with_capital_first(panel))),
        None => {}
    }
    if parts.is_empty() {
        return "Pointed at the editor".into();
    }
    with_capital_first(&parts.join(", "))
}

fn brand(input: Input<'_>) -> String {
    if input
        .0
        .get("style")
        .is_some_and(uncut_compat::json::is_truthy)
    {
        let kit = input
            .text("name")
            .or_else(|| input.text("kit"))
            .unwrap_or("the brand kit");
        return format!("Wrote a style guide into {kit}");
    }
    let name = input.text("name").map(|name| format!(" {name}"));
    format!("Saved the brand kit{}", name.unwrap_or_default())
}
