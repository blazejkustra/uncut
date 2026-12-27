//! `library_search` and `library_add`: the sound library.

use std::collections::HashSet;

use serde_json::{Value, json};
use uncut_compat::json::number;
use uncut_compat::number::round;
use uncut_core::library::{
    BundledSound, Query, SoundFile, find_bundled, find_files, limit_sentence,
};
use uncut_model::{Id, JsonField, Media, Object, Op, Project};
use uncut_protocol::agent::TurnEdit;
use uncut_protocol::{
    AddedSound, FolderSound, LibraryFind, LibraryFolders, LibraryHit, LibraryKind, LibraryLength,
    LibraryLicence, LibraryResult, LibrarySearch, LibrarySource, LimitScope, SoundFolder,
    SoundFoldersAsked, call as ask,
};
use uncut_store::EditingSession;

use super::arguments::{given, is_on, text, words};
use super::import::line_of;
use super::made::{Edited, Editor, problems_of};
use super::{Arguments, Call, ToolAnswer};
use crate::js::head;

const HITS_SHOWN: usize = 8;
const SOUNDS_SHOWN: usize = 16;
const YOURS_SHOWN: usize = 12;
const LONGEST_STEM: usize = 40;
const NO_MUSIC: &str = "No online music came back. Check the user's own music (source included). If there's still none, don't go on as if the film had music: say in your reply that it has none and why, or ask_user for a song.";
const OWN_MUSIC: &str = "Files from the user's own sound folders and Music library (theirs to use). Uncut ships no music. library_add copies one into the project; beat_grid then gives its tempo.";
const NO_FOLDERS: &str = "The user hasn't added a sound folder or their Music library (the Audio tab's Your folders or Music library). Uncut ships no music: ask the user for a song or a folder of their music, or search online (library_search kind music, no source).";
const BUNDLED: &str = "Bundled CC0 sounds (no credit needed); `yours` are files from the user's own sound folders (theirs to use). library_add copies one into the project; start one peakFrame frames before its event so its loudest moment lands on it. Sound effects go only on real visual events (project_check's sound profile sets how many), 6 to 12 dB under the music; onlyWhenAsked ones (memes, crowds) only when the user asked for that joke (D207).";
const CREDIT: &str = "CC BY sounds need credit in the video's description (project_read lists credits). library_add downloads one into the project.";
const LIMITED: &str = "Use the bundled sound effects or the user's own music meanwhile (library_search with source included).";
const WHICH: &str = "id must be a library_search hit id (openverse:…, freesound:…), a bundled sound (sfx:…) or one of the user's (folder:…).";

pub async fn search(call: Call) -> ToolAnswer {
    let kind = match text(&call.arguments, "kind") {
        Some("music") => LibraryKind::Music,
        Some("sfx") => LibraryKind::Sfx,
        _ => return ToolAnswer::refused("kind must be \"music\" or \"sfx\"."),
    };
    let query = words(&call.arguments, "query").unwrap_or_default();
    let fps = call.view.project.canvas.fps;
    if text(&call.arguments, "source") == Some("included") {
        return ToolAnswer::value(&match kind {
            LibraryKind::Music => own_music(&folders(&call).await, query),
            LibraryKind::Sfx => included(&call, query, fps).await,
        });
    }
    let asked = match online(&call.arguments, kind, query) {
        Ok(asked) => asked,
        Err(problem) => return ToolAnswer::refused(problem),
    };
    match ask::<LibraryFind>(&call.caller.hosts().client, asked).await {
        Err(refusal) => ToolAnswer::refused(match kind {
            LibraryKind::Music => format!("{} {NO_MUSIC}", refusal.message),
            LibraryKind::Sfx => refusal.message,
        }),
        Ok(result) => match limit_of(&result) {
            Some(limit) => ToolAnswer::refused_with(&json!({
                "hits": [],
                "limit": limit,
                "note": LIMITED,
            })),
            None => ToolAnswer::value(&found(&result, kind, fps)),
        },
    }
}

fn online(
    arguments: &Arguments,
    kind: LibraryKind,
    query: &str,
) -> Result<LibrarySearch, &'static str> {
    if query.is_empty() {
        return Err("query must say what to search for, e.g. whoosh, bass boom, upbeat piano.");
    }
    let source = match given(arguments, "source") {
        None => None,
        Some(source) => Some(match source.as_str() {
            Some("openverse") => LibrarySource::Openverse,
            Some("freesound") => LibrarySource::Freesound,
            _ => return Err("source must be \"openverse\", \"freesound\" or \"included\"."),
        }),
    };
    let length = match text(arguments, "length") {
        Some("short") => Some(LibraryLength::Short),
        Some("medium") => Some(LibraryLength::Medium),
        Some("long") => Some(LibraryLength::Long),
        _ => None,
    };
    Ok(LibrarySearch {
        kind,
        query: query.to_string(),
        source,
        licence: (text(arguments, "license") == Some("cc0")).then_some(LibraryLicence::Cc0),
        length,
        songs: is_on(arguments, "songs").then_some(true),
        page: arguments.get("page").and_then(Value::as_f64),
    })
}

/// None can be read when the service is closing, and then the user has none.
async fn folders(call: &Call) -> Vec<SoundFolder> {
    let asked = SoundFoldersAsked::default();
    let folders = ask::<LibraryFolders>(&call.caller.hosts().client, asked).await;
    folders.unwrap_or_default()
}

fn own_files(folders: &[SoundFolder], query: &str) -> Vec<Value> {
    let files: Vec<(&SoundFolder, &FolderSound)> = folders
        .iter()
        .flat_map(|folder| folder.sounds.iter().map(move |sound| (folder, sound)))
        .collect();
    let searched = files.iter().map(|(_, sound)| SoundFile {
        name: &sound.name,
        path: &sound.rel,
        extension: &sound.ext,
    });
    let found = find_files(query, searched).into_iter();
    let shown = found.filter_map(|at| files.get(at)).map(|(folder, sound)| {
        json!({
            "id": format!("folder:{}", sound.id),
            "title": sound.name,
            "folder": folder.name,
            "file": sound.rel,
        })
    });
    shown.collect()
}

fn own_music(folders: &[SoundFolder], query: &str) -> Value {
    let mut yours = own_files(folders, query);
    let total = yours.len();
    yours.truncate(YOURS_SHOWN);
    let mut answer = json!({ "yours": yours, "total": total });
    if total > YOURS_SHOWN {
        let more = total - YOURS_SHOWN;
        answer["more"] = format!("{more} more: narrow the query to see them.").into();
    }
    answer["note"] = if folders.is_empty() {
        NO_FOLDERS
    } else {
        OWN_MUSIC
    }
    .into();
    answer
}

async fn included(call: &Call, query: &str, fps: f64) -> Value {
    let category = text(&call.arguments, "category");
    let sounds = find_bundled(query, category);
    let mut answer = json!({});
    if sounds.len() > SOUNDS_SHOWN {
        let (more, all) = (sounds.len() - SOUNDS_SHOWN, sounds.len());
        answer["more"] = format!("{more} more of {all}: narrow it with query or category.").into();
    }
    let shown = sounds.iter().take(SOUNDS_SHOWN);
    answer["sounds"] = shown.map(|sound| bundled(sound, fps)).collect();
    if category.is_none() && !query.is_empty() {
        let mut yours = own_files(&folders(call).await, query);
        yours.truncate(YOURS_SHOWN);
        if !yours.is_empty() {
            answer["yours"] = yours.into();
        }
    }
    if let Some(note) = Query::new(query).note().filter(|_| !query.is_empty()) {
        answer["clip"] = note.into();
    }
    answer["note"] = BUNDLED.into();
    answer
}

fn bundled(sound: &BundledSound, fps: f64) -> Value {
    let mut shown = json!({
        "id": format!("sfx:{}", sound.id),
        "title": sound.title,
        "category": sound.category,
        "seconds": number(sound.seconds),
        "frames": number(round(sound.seconds * fps)),
    });
    let loudest = sound.peaks.iter().max();
    let loudest = loudest.and_then(|most| sound.peaks.iter().position(|peak| peak == most));
    if let Some(at) = loudest {
        let part = (at as f64 + 0.5) * sound.seconds * fps / sound.peaks.len() as f64;
        shown["peakFrame"] = number(round(part));
    }
    shown["author"] = sound.author.as_str().into();
    shown["license"] = "CC0".into();
    if is_only_when_asked(sound) {
        shown["onlyWhenAsked"] = true.into();
    }
    shown
}

/// Jokes, which nobody wants in a film they didn't ask them for.
fn is_only_when_asked(sound: &BundledSound) -> bool {
    ["meme", "crowd"].contains(&sound.category.as_str())
}

fn limit_of(result: &LibraryResult) -> Option<String> {
    let limit = result.limit.as_ref()?;
    let until: jiff::Timestamp = limit.until.parse().ok()?;
    let left = until.as_millisecond() - jiff::Timestamp::now().as_millisecond();
    let source = match result.source {
        LibrarySource::Openverse => "Openverse",
        LibrarySource::Freesound => "Freesound",
    };
    let is_daily = limit.scope == LimitScope::Day;
    Some(limit_sentence(source, is_daily, left as f64))
}

fn found(result: &LibraryResult, kind: LibraryKind, fps: f64) -> Value {
    let shown = result.hits.len().min(HITS_SHOWN);
    let hits = result.hits.iter().take(HITS_SHOWN);
    let mut answer = json!({
        "source": result.source,
        "total": number(result.total),
        "page": number(result.page),
        "pages": number(result.pages),
        "hits": hits.map(|hit| hit_in_words(hit, fps)).collect::<Vec<_>>(),
    });
    if result.total > shown as f64 {
        let next = if result.pages > result.page {
            format!(
                " (page {} starts after this page's {} results, not after these {shown})",
                result.page + 1.0,
                result.hits.len()
            )
        } else {
            String::new()
        };
        let more = result.total - shown as f64;
        answer["more"] =
            format!("{more} more not shown: search again with a sharper query{next}.").into();
    }
    if let Some(searched) = &result.searched {
        answer["searched"] = searched.as_str().into();
    }
    if let Some(note) = &result.note {
        answer["clip"] = note.as_str().into();
    }
    let has_no_music = kind == LibraryKind::Music && result.hits.is_empty();
    answer["note"] = if has_no_music { NO_MUSIC } else { CREDIT }.into();
    answer
}

fn hit_in_words(hit: &LibraryHit, fps: f64) -> Value {
    let source = match hit.source {
        LibrarySource::Openverse => "openverse",
        LibrarySource::Freesound => "freesound",
    };
    let mut shown = json!({
        "id": format!("{source}:{}", hit.id),
        "title": head(&hit.title, 70),
        "creator": head(&hit.creator, 40),
    });
    if let Some(seconds) = hit.seconds.filter(|seconds| *seconds != 0.0) {
        shown["frames"] = number(round(seconds * fps));
    }
    shown["license"] = match hit.licence {
        LibraryLicence::By => format!("CC BY {}", hit.licence_version).into(),
        LibraryLicence::Cc0 => "CC0".into(),
    };
    shown["tags"] = hit.tags.iter().take(3).cloned().collect();
    shown
}

pub async fn add(call: Call) -> ToolAnswer {
    let Some(id) = words(&call.arguments, "id") else {
        return ToolAnswer::refused(WHICH);
    };
    let project = &call.view.project;
    if let Some(there) = project.media.iter().find(|media| key_of(media) == Some(id)) {
        let mut answer = json!({ "media": there.id });
        if let Some(frames) = there.probe.as_ref().and_then(|probe| probe.frames) {
            answer["frames"] = number(frames);
        }
        answer["revision"] = call.view.revision.into();
        answer["note"] = format!(
            "It's already in the project as {}: put it on an audio track with timeline_edit.",
            there.id
        )
        .into();
        return ToolAnswer::value(&answer);
    }
    let Some(desk) = &call.caller.hosts().media else {
        return ToolAnswer::refused(super::import::NOT_HERE);
    };
    let added = desk
        .add_sound(call.view.folder.clone(), id.to_string())
        .await;
    match added {
        Ok(added) => {
            let make = move |session: &mut EditingSession, by: &Editor| put(session, by, &added);
            call.caller.edit(Box::new(make)).await
        }
        Err(refusal) => ToolAnswer::refused(refusal.message),
    }
}

/// The id a search gives a sound, from the media it became.
fn key_of(media: &Media) -> Option<&str> {
    media.source.as_ref()?.extra.get("libraryId")?.as_str()
}

fn put(session: &mut EditingSession, by: &Editor, added: &AddedSound) -> Edited {
    let project = session.project();
    let frames = (added.seconds * project.canvas.fps).floor().max(1.0);
    let id = free_id(&added.name, project);
    let mut source = Object::new();
    source.extend(added.source.clone());
    let media = json!({
        "id": id,
        "kind": "audio",
        "name": added.name,
        "path": added.path,
        "source": source,
        "probe": { "frames": number(frames), "hasAudio": true },
    });
    let read = Op::from_value(json!({ "op": "add_media", "media": media }));
    let op = match read {
        Ok(op) => op,
        Err(error) => return Edited::refused(error.to_string()),
    };
    let summary = format!("Added {} from the sound library", added.name);
    let after = match by.make(session, &[op], &summary) {
        Ok(after) => after,
        Err(error) => {
            let refused = json!({ "refused": error.to_string(), "details": problems_of(&error) });
            return ToolAnswer::refused_with(&refused).into();
        }
    };
    let others = by.others(session);
    let its = after.project.media.iter().find(|media| media.id == id);
    let line = its.map(|media| line_of(media, &after.project));
    let frames = number(frames);
    let answer = json!({
        "media": id,
        "path": added.path,
        "frames": frames,
        "seconds": number(added.seconds),
        "license": licence_in_words(added),
        "revision": after.revision,
        "next": format!("Put it on an audio track free at that moment with timeline_edit, e.g. {{\"op\":\"insert_item\",\"track\":\"<audio track>\",\"item\":{{\"id\":\"sfx-1\",\"type\":\"audio\",\"media\":\"{id}\",\"in\":0,\"start\":<frame>,\"duration\":{frames}}}}} (add a track first when none is free: {{\"op\":\"add_track\",\"track\":{{\"id\":\"sfx\",\"kind\":\"audio\",\"name\":\"Sound effects\"}}}})."),
    });
    Edited {
        answer: ToolAnswer::value(&answer),
        given: others.given.filter(|_| others.words.is_empty()),
        edit: Some(TurnEdit {
            revision: after.revision,
            summary,
            lines: line.into_iter().collect(),
            at: None,
            media: Some(vec![id]),
        }),
        added_tracks: Vec::new(),
    }
}

fn licence_in_words(added: &AddedSound) -> String {
    let field = |name: &str| added.source.get(name).and_then(Value::as_str);
    match field("license") {
        None => "the user's own file".to_string(),
        Some("by") => format!(
            "CC BY {}: credit \"{}\" by {} (project_read's credits has the line)",
            field("licenseVersion").unwrap_or_default(),
            field("title").unwrap_or_default(),
            field("creator").unwrap_or_default()
        ),
        Some(_) => "CC0".to_string(),
    }
}

/// "m-deep-whoosh", with a number when the project has that id.
fn free_id(name: &str, project: &Project) -> Id {
    let low = name.to_lowercase();
    let words = low.split(|letter: char| !letter.is_ascii_alphanumeric());
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let stem: String = words.join("-").chars().take(LONGEST_STEM).collect();
    let stem = if stem.is_empty() { "music" } else { &stem };
    let taken = ids_of(project);
    let id = format!("m-{stem}");
    let mut numbered = (2..).map(|number| format!("{id}-{number}"));
    if !taken.contains(&id) {
        return id;
    }
    numbered.find(|id| !taken.contains(id)).unwrap_or(id)
}

fn ids_of(project: &Project) -> HashSet<Id> {
    let sequences = || project.sequences.iter().flatten();
    let tracks = project.tracks.iter();
    let tracks = tracks.chain(sequences().flat_map(|sequence| &sequence.tracks));
    let mut ids: HashSet<Id> = project.media.iter().map(|it| it.id.clone()).collect();
    ids.extend(
        project
            .scenes
            .iter()
            .flatten()
            .map(|scene| scene.id.clone()),
    );
    ids.extend(sequences().map(|sequence| sequence.id.clone()));
    for track in tracks {
        ids.insert(track.id.clone());
        ids.extend(track.items.iter().map(|item| item.id.clone()));
    }
    ids
}
