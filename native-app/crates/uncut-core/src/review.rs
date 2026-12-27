//! Review notes: comments that somebody left on an exported review page, brought back into the
//! project from the file or the text that the page gives. All of it is someone else's text, read
//! field by field and kept as plain strings.

use serde_json::{Value, json};
use uncut_compat::json::{number, stringify};
use uncut_model::{
    Frame, JsonField as _, Object, Project, ResolveReviewNotes, ReviewNote, ReviewRegion,
    UpdateProject,
};

use crate::Layout;
use crate::plan::Plan;

pub const FORMAT: &str = "uncut.review-notes/1";
pub const TEXT_MAX: usize = 2000;
pub const AUTHOR_MAX: usize = 80;
/// Of a file, in bytes.
pub const FILE_MAX: usize = 4_000_000;
const COMMENTS_MAX: usize = 500;
const NAME_MAX: usize = 200;
const ID_MAX: usize = 32;

const NOT_NOTES: &str =
    "That isn't a review notes file. Use the file or the text the review page gives you.";
const TOO_BIG: &str = "That review notes file is too big.";
const NO_COMMENTS: &str = "That file has no comments in it.";
const OTHER_CUT: &str = "The cut has changed since this page was exported, so some notes may sit \
                         on different moments now.";
const OTHER_PROJECT: &str = "This review page was exported from a project with another name.";

#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    id: String,
    seconds: f64,
    text: String,
    author: Option<String>,
    at: Option<String>,
    region: Option<ReviewRegion>,
}

/// What a review page hands over.
#[derive(Clone, Debug, PartialEq)]
pub struct Handed {
    review: String,
    project: String,
    cut: String,
    /// Where on the timeline the reviewed video starts.
    from: Frame,
    comments: Vec<Comment>,
    /// Comments that couldn't be read.
    skipped: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    /// Nothing when every note is in the project already.
    pub plan: Option<Plan>,
    pub added: usize,
    pub already: usize,
    /// What the user should know of notes that may not fit this timeline.
    pub warnings: Vec<String>,
}

/// Reads a page's file or its copied text. What stands around it, like a greeting, is ignored.
pub fn read_notes(text: &str) -> Result<Handed, String> {
    if text.len() > FILE_MAX {
        return Err(TOO_BIG.into());
    }
    let block = text.find('{').zip(text.rfind('}'));
    let block = block.and_then(|(from, to)| text.get(from..=to));
    let raw: Option<Value> = block.and_then(|block| serde_json::from_str(block).ok());
    let raw = raw.unwrap_or_default();
    let review = raw["reviewId"].as_str().filter(|id| is_id(id));
    let is_known = raw["format"] == FORMAT;
    let (Some(review), Some(comments), true) = (review, raw["comments"].as_array(), is_known)
    else {
        return Err(NOT_NOTES.into());
    };
    if comments.len() > COMMENTS_MAX {
        return Err(format!("That file has more than {COMMENTS_MAX} comments."));
    }
    let read: Vec<Comment> = comments.iter().filter_map(comment).collect();
    Ok(Handed {
        review: review.to_owned(),
        project: clean(&raw["project"], NAME_MAX),
        cut: clean(&raw["cut"], ID_MAX),
        from: raw["from"].as_u64().unwrap_or(0) as Frame,
        skipped: comments.len() - read.len(),
        comments: read,
    })
}

fn is_id(id: &str) -> bool {
    let is_plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    (1..=ID_MAX).contains(&id.len()) && id.bytes().all(is_plain)
}

fn is_time(at: &str) -> bool {
    let shape = |(index, byte): (usize, u8)| match index {
        4 | 7 => byte == b'-',
        10 => byte == b'T',
        _ => byte.is_ascii_digit() || (index > 10 && matches!(byte, b':' | b'.')),
    };
    let time = at.strip_suffix('Z').unwrap_or_default();
    (12..=40).contains(&time.len()) && time.bytes().enumerate().all(shape)
}

/// Text without control characters and those that turn its direction, cut to a length.
fn clean(value: &Value, most: usize) -> String {
    let is_unsafe = |it: char| {
        let is_control = it.is_control() && it != '\n' && it != '\t';
        is_control || matches!(it, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let text = value.as_str().unwrap_or_default().replace("\r\n", "\n");
    let text: String = text
        .replace('\r', "\n")
        .chars()
        .filter(|it| !is_unsafe(*it))
        .collect();
    text.trim().chars().take(most).collect()
}

fn comment(raw: &Value) -> Option<Comment> {
    let id = raw["id"].as_str().filter(|id| is_id(id))?;
    let seconds = raw["seconds"].as_f64().filter(|seconds| *seconds >= 0.0)?;
    let text = Some(clean(&raw["text"], TEXT_MAX)).filter(|text| !text.is_empty())?;
    let author = Some(clean(&raw["author"], AUTHOR_MAX)).filter(|author| !author.is_empty());
    let at = raw["at"].as_str().filter(|at| is_time(at));
    Some(Comment {
        id: id.to_owned(),
        seconds,
        text,
        author,
        at: at.map(str::to_owned),
        region: region(&raw["region"]),
    })
}

fn region(raw: &Value) -> Option<ReviewRegion> {
    let rounded = |share: f64| (share * 1e4).round() / 1e4;
    let share = |key: &str| Some(rounded(raw[key].as_f64()?.clamp(0.0, 1.0)));
    let (x, y, w, h) = (share("x")?, share("y")?, share("w")?, share("h")?);
    let is_seen = w > 0.0 && h > 0.0 && x < 1.0 && y < 1.0;
    is_seen.then(|| ReviewRegion::new(x, y, w.min(rounded(1.0 - x)), h.min(rounded(1.0 - y))))
}

/// Stands for the picture and the sound of a cut. Notes that come and go don't change it.
pub fn cut_of(project: &Project) -> String {
    let tracks: Vec<Value> = project.tracks.iter().map(|it| it.to_value()).collect();
    let text = stringify(&json!([project.canvas.to_value(), tracks]));
    let hash = text.encode_utf16().fold(0x811c_9dc5_u32, |hash, unit| {
        (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
    });
    format!("{hash:x}")
}

/// The edit that adds a page's comments as notes. Those that are here already stay as they are, so
/// a resolved one stays resolved.
pub fn import_notes(project: &Project, handed: &Handed) -> Result<Import, String> {
    if handed.comments.is_empty() {
        return Err(NO_COMMENTS.into());
    }
    let end = Layout::new(&project.tracks).duration;
    let mut notes: Vec<ReviewNote> = project.review_notes.iter().flatten().cloned().collect();
    let before = notes.len();
    for comment in &handed.comments {
        let id = format!("rn-{}-{}", handed.review, comment.id);
        if notes.iter().all(|note| note.id != id) {
            let frame = handed.from + (comment.seconds * project.canvas.fps).round();
            notes.push(note_of(id, frame.min(end), comment));
        }
    }
    let added = notes.len() - before;
    let summary = format!("Imported {}", counted(added, "review note"));
    Ok(Import {
        plan: (added > 0).then(|| Plan::new(vec![put(notes).into()], summary)),
        added,
        already: handed.comments.len() - added,
        warnings: warnings(project, handed),
    })
}

fn note_of(id: String, frame: Frame, comment: &Comment) -> ReviewNote {
    let mut note = ReviewNote::new(id, frame, comment.text.clone());
    note.author = comment.author.clone();
    note.at = comment.at.clone();
    note.region = comment.region.clone();
    note
}

fn warnings(project: &Project, handed: &Handed) -> Vec<String> {
    let mut warnings = Vec::new();
    if handed.cut != cut_of(project) {
        warnings.push(OTHER_CUT.to_owned());
    }
    if handed.project != project.name {
        warnings.push(OTHER_PROJECT.to_owned());
    }
    if handed.skipped > 0 {
        let comments = counted(handed.skipped, "comment");
        warnings.push(format!("{comments} in the file couldn't be read."));
    }
    warnings
}

fn counted(count: usize, thing: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {thing}{plural}")
}

fn put(mut notes: Vec<ReviewNote>) -> UpdateProject {
    notes.sort_by(|a, b| a.frame.total_cmp(&b.frame));
    let list: Vec<Value> = notes.iter().map(|note| note.to_value()).collect();
    let value = if list.is_empty() {
        Value::Null
    } else {
        Value::Array(list)
    };
    UpdateProject::new(Object::from_iter([("reviewNotes".to_owned(), value)]))
}

pub fn remove_note(project: &Project, id: &str) -> Plan {
    let notes = project.review_notes.iter().flatten();
    let left = notes.filter(|note| note.id != id).cloned().collect();
    Plan::new(vec![put(left).into()], "Removed a review note")
}

pub fn resolve_note(id: &str, resolved: bool) -> Plan {
    let mut op = ResolveReviewNotes::new(vec![id.to_owned()]);
    op.resolved = Some(resolved);
    let summary = match resolved {
        true => "Resolved a review note",
        false => "Reopened a review note",
    };
    Plan::new(vec![op.into()], summary)
}

/// What the page has to know, and gives back with the comments.
pub fn manifest(project: &Project, review: &str, from: Frame, size: (u32, u32)) -> Value {
    json!({
        "format": FORMAT,
        "reviewId": review,
        "project": project.name,
        "cut": cut_of(project),
        "fps": number(project.canvas.fps),
        "from": number(from),
        "width": size.0,
        "height": size.1,
        "fileName": format!("{}.uncut-review.json", file_name(&project.name)),
        "textMax": TEXT_MAX,
        "authorMax": AUTHOR_MAX,
    })
}

fn file_name(name: &str) -> String {
    let words = name.split(|it: char| !it.is_alphanumeric());
    let words: Vec<&str> = words.filter(|word| !word.is_empty()).collect();
    if words.is_empty() {
        "review".to_owned()
    } else {
        words.join("-")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        let clip = json!({ "id": "c1", "type": "clip", "media": "m1", "in": 0, "start": 0, "duration": 300 });
        let project = json!({
            "format": "uncut/0", "name": "Launch film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [], "tracks": [{ "id": "v1", "kind": "video", "name": "Main", "items": [clip] }],
        });
        Project::from_value(project).unwrap()
    }

    fn handed(project: &Project, comments: Value) -> String {
        let mut page = manifest(project, "abc123", 30.0, (1280, 720));
        page["comments"] = comments;
        format!("Hi! Here are my notes:\n{page}\nThanks")
    }

    fn applied(project: &Project, import: &Import) -> Project {
        let mut project = project.clone();
        let plan = import.plan.as_ref().unwrap();
        let op = plan.ops[0].to_value();
        let notes = Vec::from_value(op["set"]["reviewNotes"].clone()).unwrap();
        project.review_notes = Some(notes);
        project
    }

    #[test]
    fn a_pages_comments_become_notes_at_their_moments_once() {
        let project = project();
        let text = handed(
            &project,
            json!([
                { "id": "b", "seconds": 4.5, "text": "Too dark", "author": "Ola",
                  "at": "2026-12-27T10:00:00.000Z",
                  "region": { "x": 0.25, "y": 0.5, "w": 0.9, "h": 0.2 } },
                { "id": "a", "seconds": 1.0, "text": " Cut\u{202e} this\u{0007} \r\nplease " },
                { "id": "c", "seconds": 900.0, "text": "After the end" },
                { "id": "not an id", "seconds": 1.0, "text": "x" },
            ]),
        );
        let notes = read_notes(&text).unwrap();
        let import = import_notes(&project, &notes).unwrap();
        assert_eq!((import.added, import.already), (3, 0));
        assert_eq!(import.warnings, ["1 comment in the file couldn't be read."]);
        let mut project = applied(&project, &import);
        let kept = project.review_notes.as_mut().unwrap();
        let frames: Vec<_> = kept.iter().map(|note| note.frame).collect();
        assert_eq!(frames, [60.0, 165.0, 300.0]);
        assert_eq!(kept[0].text, "Cut this \nplease");
        assert_eq!(kept[1].region.as_ref().unwrap().w, 0.75);
        kept[0].resolved = Some(true);
        let again = import_notes(&project, &notes).unwrap();
        assert_eq!((again.plan, again.added, again.already), (None, 0, 3));
    }

    #[test]
    fn notes_of_another_cut_are_told_and_other_files_refused() {
        let project = project();
        let text = handed(&project, json!([{ "id": "a", "seconds": 1, "text": "x" }]));
        let mut other = project.clone();
        other.canvas.width = 1080.0;
        other.name = "Other".into();
        let import = import_notes(&other, &read_notes(&text).unwrap()).unwrap();
        assert_eq!(import.warnings, [OTHER_CUT, OTHER_PROJECT]);
        for wrong in [
            "",
            "hello",
            "{}",
            "}{",
            r#"{"format":"uncut.review-notes/1"}"#,
        ] {
            assert_eq!(read_notes(wrong).unwrap_err(), NOT_NOTES);
        }
        let none = read_notes(&handed(&project, json!([]))).unwrap();
        assert_eq!(import_notes(&project, &none).unwrap_err(), NO_COMMENTS);
    }
}
