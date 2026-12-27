//! What an open project has to say in a brief: its media, its kit, its canvas, and the song's beats
//! when they were measured already.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;
use uncut_analysis::{Analyzer, bars_of, cached_result};
use uncut_model::timeline::main_end;
use uncut_model::{Media, MediaKind, Project};
use uncut_protocol::{BrandColour, BrandKit};

const LONGEST_LIST: usize = 60;
const MOST_SONGS: usize = 6;
const BEATS_IN_BAR: usize = 4;

pub type Values = BTreeMap<&'static str, String>;

struct Song<'a> {
    media: &'a Media,
    beats: Option<Value>,
}

/// 8.5 s, 28 s, 1:05.
fn duration(seconds: f64) -> String {
    if seconds < 60.0 {
        return format!("{} s", (seconds * 10.0).round() / 10.0);
    }
    let whole = seconds.round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// 0:14.2.
fn moment(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    format!("{}:{:02}.{}", tenths / 600, tenths % 600 / 10, tenths % 10)
}

fn rounded(number: f64, digits: i32) -> f64 {
    let scale = 10_f64.powi(digits);
    (number * scale).round() / scale
}

fn aspect(width: f64, height: f64) -> String {
    let (mut a, mut b) = (width as u64, height as u64);
    while b != 0 {
        (a, b) = (b, a % b);
    }
    let (across, down) = (width as u64 / a.max(1), height as u64 / a.max(1));
    match across <= 64 && down <= 64 {
        true => format!("{across}:{down}"),
        false => format!("{}:1", rounded(width / height, 2)),
    }
}

fn seconds_of(media: &Media, fps: f64) -> Option<f64> {
    let frames = media.probe.as_ref()?.frames?;
    (frames > 0.0).then_some(frames / fps)
}

fn media_line(media: &Media, fps: f64) -> String {
    let probe = media.probe.as_ref();
    let kind = match media.kind {
        MediaKind::Video => "video",
        MediaKind::Image => "image",
        MediaKind::Audio => "audio",
    };
    let mut parts = vec![kind.to_string()];
    if media.kind != MediaKind::Image {
        parts.extend(seconds_of(media, fps).map(duration));
    }
    if media.kind == MediaKind::Video {
        let own = probe.and_then(|probe| probe.fps);
        parts.extend(own.map(|fps| format!("{} fps", rounded(fps, 3))));
    }
    if media.kind != MediaKind::Audio {
        let size = probe.and_then(|probe| Some((probe.width?, probe.height?)));
        parts.extend(size.map(|(width, height)| format!("{width} x {height}")));
    }
    if media.kind == MediaKind::Video {
        let sound = probe.and_then(|probe| probe.has_audio);
        parts.extend(sound.map(|has| if has { "with sound" } else { "no sound" }.to_string()));
    }
    format!("- {}: {}", media.name, parts.join(", "))
}

fn list_of(media: &[&Media], fps: f64) -> String {
    let lines = media.iter().take(LONGEST_LIST);
    let mut lines: Vec<_> = lines.map(|media| media_line(media, fps)).collect();
    if media.len() > LONGEST_LIST {
        lines.push(format!("- and {} more", media.len() - LONGEST_LIST));
    }
    lines.join("\n")
}

fn is_from_a_drone(name: &str) -> bool {
    let name = name.to_lowercase();
    let words = ["drone", "aerial", "fpv", "mavic"];
    words.iter().any(|word| name.contains(word))
}

fn line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn bullets(lines: &[String]) -> String {
    let lines = lines.iter().map(|text| line(text));
    let lines = lines.filter(|text| !text.is_empty());
    let lines: Vec<_> = lines.map(|text| format!("- {text}")).collect();
    lines.join("\n")
}

/// One role in each line, in the order they first appear.
fn palette(colours: &[BrandColour]) -> String {
    let mut roles: Vec<(&str, Vec<String>)> = Vec::new();
    for colour in colours {
        let shown = match &colour.name {
            Some(name) if *name != colour.role => format!("{} ({name})", colour.hex),
            _ => colour.hex.clone(),
        };
        match roles.iter_mut().find(|(role, _)| *role == colour.role) {
            Some((_, all)) => all.push(shown),
            None => roles.push((&colour.role, vec![shown])),
        }
    }
    let lines = roles.into_iter().map(|(role, all)| match role {
        "" => format!("- {}", all.join(", ")),
        role => format!("- {role}: {}", all.join(", ")),
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn fonts(kit: &BrandKit) -> Vec<String> {
    let mut faces: Vec<(&str, Option<&String>, Vec<&str>)> = Vec::new();
    for font in &kit.fonts {
        let is_same = |face: &&mut (&str, Option<&String>, Vec<&str>)| {
            face.0 == font.family && face.1 == font.file.as_ref()
        };
        match faces.iter_mut().find(is_same) {
            Some((_, _, roles)) if !roles.contains(&&*font.role) => roles.push(&font.role),
            Some(_) => {}
            None => faces.push((&font.family, font.file.as_ref(), vec![&font.role])),
        }
    }
    let shown = faces.into_iter().map(|(family, file, roles)| {
        let roles: Vec<_> = roles.into_iter().filter(|role| !role.is_empty()).collect();
        let file = file.map_or("not in the kit as a file", |file| file);
        match roles.is_empty() {
            true => format!("{family} ({file})"),
            false => format!("{family} for {} ({file})", roles.join(" and ")),
        }
    });
    shown.collect()
}

fn of_kit(kit: &BrandKit, files: &[String], values: &mut Values) {
    let logos = [
        (&kit.logos.dark, "on dark"),
        (&kit.logos.light, "on light"),
        (&kit.logos.mark, "the mark"),
    ];
    let logos: Vec<_> = logos
        .into_iter()
        .filter_map(|(file, place)| Some((file.as_ref()?, place)))
        .collect();
    let faces = fonts(kit);
    let mut lines = vec![format!("\"{}\" brand kit", kit.name)];
    let mut say = |name: &str, all: Vec<String>| {
        if !all.is_empty() {
            lines.push(format!("- {name}: {}", all.join(", ")));
        }
    };
    let logo_files = logos.iter().map(|(file, _)| (*file).clone()).collect();
    say("Logos (use these files, never redraw them)", logo_files);
    say("Fonts", faces.clone());
    let colours = kit.colors.iter().map(|colour| match &colour.name {
        Some(name) => format!("{} {name} ({})", colour.hex, colour.role),
        None => format!("{} {}", colour.hex, colour.role)
            .trim_end()
            .to_string(),
    });
    say("Colours", colours.collect());
    let is_used = |file: &&String| {
        logos.iter().any(|(logo, _)| logo == file)
            || kit
                .fonts
                .iter()
                .any(|font| font.file.as_ref() == Some(file))
    };
    let others = files.iter().filter(|file| !is_used(file)).cloned();
    say("Other files", others.collect());
    say("About", kit.about.iter().map(|text| line(text)).collect());
    let tone = line(&kit.tone);
    say(
        "Tone",
        Some(tone).filter(|it| !it.is_empty()).into_iter().collect(),
    );
    let taglines = kit
        .taglines
        .iter()
        .map(|text| format!("\"{}\"", line(text)));
    let taglines: Vec<_> = taglines.collect();
    say("Taglines", taglines.clone());
    say("URLs", kit.urls.clone());
    values.insert("kit", lines.join("\n"));
    values.insert("product", line(&kit.name));
    values.insert("palette", palette(&kit.colors));
    values.insert("fonts", faces.join("; "));
    let placed = logos
        .iter()
        .map(|(file, place)| format!("{file} ({place})"));
    values.insert("logos", placed.collect::<Vec<_>>().join(", "));
    let screens = kit.examples.iter().filter(|name| files.contains(name));
    values.insert("screens", bullets(&screens.cloned().collect::<Vec<_>>()));
    values.insert("look", bullets(&kit.dos));
    values.insert("avoid", bullets(&kit.donts));
    values.insert("tagline", taglines.first().cloned().unwrap_or_default());
    values.insert("url", kit.urls.first().cloned().unwrap_or_default());
    if files.iter().any(|file| file == "claude-mark.svg") {
        let text = "claude-mark.svg from the kit, put in as it is (never redrawn, recoloured or swapped for another icon)";
        values.insert("claude-mark", text.to_string());
    }
}

/// The analysed song with a steady beat, else the longest sound.
fn song<'a>(folder: &Path, project: &'a Project) -> Option<Song<'a>> {
    let sounds = project.media.iter().map(|media| &**media);
    let mut sounds: Vec<_> = sounds
        .filter(|media| media.kind == MediaKind::Audio)
        .collect();
    let length = |media: &Media| seconds_of(media, project.canvas.fps).unwrap_or(0.0);
    sounds.sort_by(|a, b| length(b).total_cmp(&length(a)));
    let beats = |media: &Media| {
        let file = folder.join(&media.path);
        cached_result(folder, &file, Analyzer::Beats).filter(|it| it["hasAudio"] == true)
    };
    let mut songs = sounds.iter().take(MOST_SONGS).map(|media| Song {
        media,
        beats: beats(media),
    });
    let has_beat = |song: &Song| song.beats.as_ref().is_some_and(|it| it["bpm"].is_number());
    let steady = songs.find(has_beat);
    steady.or_else(|| {
        let media = sounds.first()?;
        Some(Song {
            media,
            beats: beats(media),
        })
    })
}

fn of_beats(result: &Value, span: Option<f64>, values: &mut Values) {
    let beats = result["beats"].as_array().into_iter().flatten();
    let beats: Vec<f64> = beats.filter_map(Value::as_f64).collect();
    let Some(bpm) = result["bpm"].as_f64().filter(|_| !beats.is_empty()) else {
        return;
    };
    let bars = bars_of(result);
    let tempo = format!("{} BPM", rounded(bpm, 1));
    let count = beats
        .iter()
        .filter(|beat| span.is_none_or(|span| **beat < span));
    let count = count.count();
    let during = span.map(|span| format!(" in {}", duration(span)));
    let during = during.unwrap_or_default();
    let beat = 60.0 / bpm;
    let bar = beat * BEATS_IN_BAR as f64;
    let mut grid = vec![format!(
        "{tempo}: a beat every {} s, a bar of 4 beats every {} s",
        rounded(beat, 2),
        rounded(bar, 2)
    )];
    if let Some(first) = beats.get(bars.first) {
        grid.push(format!(
            "the first downbeat at {} into the song",
            moment(*first)
        ));
    }
    grid.push(format!(
        "{count} beats ({} bars){during}",
        count / BEATS_IN_BAR
    ));
    if let Some(drop) = bars.drop {
        let place = drop.beat.saturating_sub(bars.first) / BEATS_IN_BAR + 1;
        let at = moment(drop.seconds);
        grid.push(format!("the drop on bar {place}, at {at}"));
        let text = format!("{at} into the song (beat {})", drop.beat + 1);
        values.insert("drop", text);
    }
    values.insert("tempo", tempo);
    values.insert("beats", format!("{count} beats{during}"));
    values.insert("grid", grid.join("; "));
}

/// "30 s", "1 min", "0:45" as the brief has it.
fn seconds_in(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase();
    if let Some((minutes, seconds)) = text.split_once(':') {
        let seconds: String = seconds.chars().take_while(char::is_ascii_digit).collect();
        let minutes: f64 = minutes.trim().parse().ok()?;
        return Some(minutes * 60.0 + seconds.parse::<f64>().ok()?);
    }
    let start = text.find(|letter: char| letter.is_ascii_digit())?;
    let rest = &text[start..];
    let end = rest.find(|letter: char| !letter.is_ascii_digit() && letter != '.');
    let (number, unit) = rest.split_at(end.unwrap_or(rest.len()));
    let number: f64 = number.trim_end_matches('.').parse().ok()?;
    let is_minutes = unit.trim_start().starts_with('m');
    Some(if is_minutes { number * 60.0 } else { number })
}

pub fn values(
    folder: &Path,
    project: &Project,
    kit: Option<(&BrandKit, Vec<String>)>,
    brief_length: Option<&str>,
) -> Values {
    let mut values = Values::new();
    let canvas = &project.canvas;
    let fps = canvas.fps;
    values.insert("project", project.name.trim().to_string());
    let media: Vec<&Media> = project.media.iter().map(|media| &**media).collect();
    values.insert("media", list_of(&media, fps));
    let footage = media.iter().copied();
    let footage: Vec<_> = footage
        .filter(|media| media.kind != MediaKind::Audio)
        .collect();
    values.insert("footage", list_of(&footage, fps));
    if !footage.is_empty() {
        let mut clips = footage.iter().filter(|it| it.kind == MediaKind::Video);
        let is_drone = clips.clone().next().is_some() && clips.all(|it| is_from_a_drone(&it.name));
        let kind = if is_drone { "drone footage" } else { "footage" };
        values.insert("footage-kind", kind.to_string());
    }
    let (width, height) = (canvas.width, canvas.height);
    values.insert(
        "canvas",
        format!(
            "{width} x {height} ({}), {} fps",
            aspect(width, height),
            rounded(fps, 3)
        ),
    );
    let song = song(folder, project);
    let song_length = song.as_ref().and_then(|song| seconds_of(song.media, fps));
    let timeline = Some(main_end(project) / fps).filter(|length| *length > 0.0);
    let length = brief_length
        .and_then(seconds_in)
        .or(timeline)
        .or(song_length);
    values.insert("length", length.map(duration).unwrap_or_default());
    if let Some((kit, files)) = kit {
        of_kit(kit, &files, &mut values);
    }
    if let Some(song) = &song {
        if let Some(result) = &song.beats {
            of_beats(result, length.or(song_length), &mut values);
        }
        let own = [
            Some(song.media.name.clone()),
            song_length.map(duration),
            values.get("tempo").cloned(),
            song.beats
                .as_ref()
                .and_then(|result| bars_of(result).drop)
                .map(|drop| format!("drop at {}", moment(drop.seconds))),
        ];
        let own: Vec<_> = own.into_iter().flatten().collect();
        values.insert("music", own.join(", "));
    }
    values
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::JsonField as _;

    use super::*;

    #[test]
    fn a_project_says_what_it_has() {
        let project = json!({
            "format": "uncut/0", "name": "Launch", "tracks": [],
            "canvas": { "width": 1080, "height": 1350, "fps": 60 },
            "media": [
                { "id": "a", "kind": "video", "name": "drone-coast.mp4", "path": "a.mp4",
                  "probe": { "frames": 510, "fps": 29.97, "width": 3840, "height": 2160, "hasAudio": false } },
                { "id": "s", "kind": "audio", "name": "song.wav", "path": "s.wav", "probe": { "frames": 3900 } },
            ],
        });
        let project = Project::from_value(project).unwrap();
        let kit = BrandKit {
            name: "Acme".into(),
            dos: vec!["Big type".into()],
            ..BrandKit::default()
        };
        let values = values(Path::new("/nowhere"), &project, Some((&kit, vec![])), None);
        assert_eq!(
            values["footage"],
            "- drone-coast.mp4: video, 8.5 s, 29.97 fps, 3840 x 2160, no sound"
        );
        assert_eq!(values["footage-kind"], "drone footage");
        assert_eq!(values["canvas"], "1080 x 1350 (4:5), 60 fps");
        assert_eq!(values["length"], "1:05");
        assert_eq!(values["music"], "song.wav, 1:05");
        assert_eq!(
            (&*values["product"], &*values["look"]),
            ("Acme", "- Big type")
        );
    }

    #[test]
    fn a_length_of_a_brief_is_read_as_people_write_it() {
        let read = ["about 30 s", "1 min", "0:45", "1.5 minutes", "short"].map(seconds_in);
        assert_eq!(read, [Some(30.0), Some(60.0), Some(45.0), Some(90.0), None]);
    }
}
