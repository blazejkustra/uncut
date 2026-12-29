//! `project_peek`: a look at another project, which reads files and writes nothing.

use std::collections::BTreeMap;
use std::fs;

use serde_json::{Map, Value, json};
use uncut_compat::json::parse;

use super::arguments::text;
use super::import_plan::Place;
use super::{Call, ToolAnswer};
use crate::js::patterns_in_any_case;
use crate::permissions::hide_secrets;
use crate::permissions::paths::{Reference, inside, reference};
use crate::posix;

/// A whole graphic goes into the conversation.
const LARGEST_GRAPHIC: u64 = 64 * 1024;
const LARGEST_PROJECT: u64 = 64 * 1024 * 1024;
const BRIEF: [&str; 8] = [
    "film",
    "audience",
    "duration",
    "formats",
    "visual",
    "hardLines",
    "type",
    "skills",
];
const NOTE: &str = "Read-only. project_peek with graphic gives one file; media_search finds its footage. Copy the look, not the words: this project's brief decides.";
const CLOSED: &str = "Not done: after web content, other projects are read only on the user's say. Read the file with Read, which asks them.";

patterns_in_any_case! {
    GRAPHIC = r"^[A-Za-z0-9_][A-Za-z0-9_ .-]*\.(?:html|js|css|svg|json)$";
}

pub async fn peek(call: Call) -> ToolAnswer {
    let place = Place::of(&call).await;
    if place.is_only_here {
        return ToolAnswer::refused(CLOSED);
    }
    let asked = |name: &str| text(&call.arguments, name).map(str::to_string);
    let (project, graphic) = (asked("project").unwrap_or_default(), asked("graphic"));
    let looked = tokio::task::spawn_blocking(move || look(&project, graphic.as_deref(), &place));
    match looked.await {
        Ok(Ok(found)) => ToolAnswer::value(&found),
        Ok(Err(problem)) => ToolAnswer::refused(problem),
        Err(_) => ToolAnswer::refused("The project couldn't be read."),
    }
}

const NO_NAME: &str = "graphic is a file name from this project's graphics list.";

/// Another project, and from where it is looked at.
struct Other<'a> {
    folder: String,
    here: &'a Place,
}

impl Other<'_> {
    /// The file without links, when it may be read there.
    fn readable(&self, name: &str) -> Option<String> {
        let path = fs::canonicalize(posix::join(&self.folder, name)).ok()?;
        let path = path.into_os_string().into_string().ok()?;
        let is_its = inside(&path, &self.folder) && may_read(&path, self.here);
        is_its.then_some(path)
    }

    fn json(&self, name: &str) -> Option<Value> {
        let path = self.readable(name)?;
        let is_sane = fs::metadata(&path).ok()?.len() <= LARGEST_PROJECT;
        let text = is_sane.then(|| fs::read_to_string(path).ok())??;
        parse(&text).ok()
    }

    fn graphic(&self, name: &str) -> Option<(String, u64)> {
        let path = self.readable(&format!("graphics/{name}"))?;
        let folder = posix::join(&self.folder, "graphics");
        let found = fs::metadata(&path).ok()?;
        let is_its = path != folder && inside(&path, &folder) && found.is_file();
        is_its.then_some((path, found.len()))
    }
}

fn may_read(path: &str, here: &Place) -> bool {
    let (project, data) = (here.real(&here.project), here.real(&here.data_folder));
    reference(path, &project, &here.home, Some(&data)) == Some(Reference::Read)
}

fn look(asked: &str, graphic: Option<&str>, here: &Place) -> Result<Value, String> {
    let folder = folder_of(asked, here).and_then(|folder| fs::canonicalize(folder).ok());
    let folder = folder.and_then(|folder| folder.into_os_string().into_string().ok());
    let folder = folder.ok_or_else(|| {
        format!("There's no project at {asked}. Pass its .uncut folder, or its name when it sits beside this project.")
    })?;
    if !may_read(&posix::join(&folder, "project.json"), here) {
        return Err(format!(
            "{asked} isn't another project Uncut can read (this project itself and folders in ~/Library or hidden ones aren't)."
        ));
    }
    let other = Other { folder, here };
    if let Some(name) = graphic {
        return one_graphic(&other, name);
    }
    let project = other.json("project.json").filter(Value::is_object);
    let project = project.ok_or_else(|| format!("{asked} has no readable project.json."))?;
    let brief = other.json("brief.json").unwrap_or_default();
    let tracks = project["tracks"].as_array().map(Vec::as_slice);
    let mut found = json!({});
    for key in ["name", "canvas"] {
        if let Some(value) = project.get(key) {
            found[key] = value.clone();
        }
    }
    found["brief"] = without_secrets(picked(&brief, &BRIEF));
    found["look"] = picked(&project, &["theme", "master"]);
    found["tracks"] = tracks.unwrap_or_default().iter().map(outline).collect();
    found["graphics"] = graphics(&other);
    found["note"] = NOTE.into();
    Ok(found)
}

/// A path, or the name of a project beside this one.
fn folder_of(asked: &str, here: &Place) -> Option<String> {
    if asked == "~" || asked.starts_with("~/") {
        return Some(posix::join(&here.home, &asked[1..]));
    }
    if asked.starts_with('/') {
        return Some(asked.to_string());
    }
    if asked.contains('/') || asked.starts_with('.') {
        return None;
    }
    let name = match asked.to_lowercase().ends_with(".uncut") {
        true => asked.to_string(),
        false => format!("{asked}.uncut"),
    };
    Some(posix::join(posix::dirname(&here.project), &name))
}

fn one_graphic(other: &Other, name: &str) -> Result<Value, String> {
    if !GRAPHIC.is_match(name) {
        return Err(NO_NAME.into());
    }
    let missing = || format!("There's no graphic {name} to read in that project.");
    let (path, bytes) = other.graphic(name).ok_or_else(missing)?;
    if bytes > LARGEST_GRAPHIC {
        return Err(format!(
            "{name} is {bytes} bytes, over the {LARGEST_GRAPHIC} a peek shows. Use Read with an offset and limit."
        ));
    }
    let text = fs::read_to_string(path).map_err(|_| missing())?;
    let kind = match name.to_lowercase().ends_with(".html") {
        true => "html",
        false => "source",
    };
    Ok(json!({ "graphic": name, "bytes": bytes, kind: hide_secrets(&text) }))
}

fn graphics(other: &Other) -> Value {
    let folder = other.readable("graphics");
    let entries = folder.and_then(|folder| fs::read_dir(folder).ok());
    let names = entries.into_iter().flatten().flatten();
    let names = names.filter_map(|entry| entry.file_name().into_string().ok());
    let sizes = names.filter(|name| GRAPHIC.is_match(name));
    let sizes = sizes.filter_map(|name| {
        let (_, bytes) = other.graphic(&name)?;
        Some((name, bytes))
    });
    let sizes: BTreeMap<_, _> = sizes.collect();
    let shown = sizes.into_iter();
    shown
        .map(|(name, bytes)| json!({ "name": name, "bytes": bytes }))
        .collect()
}

fn outline(track: &Value) -> Value {
    let mut types = Map::new();
    for item in track["items"].as_array().into_iter().flatten() {
        if let Some(kind) = item["type"].as_str() {
            let count = types.get(kind).and_then(Value::as_u64).unwrap_or_default();
            types.insert(kind.to_string(), (count + 1).into());
        }
    }
    let mut shown = picked(track, &["id", "kind", "name"]);
    if let Some(role) = track
        .get("role")
        .filter(|role| uncut_compat::json::is_truthy(role))
    {
        shown["role"] = role.clone();
    }
    shown["types"] = types.into();
    shown
}

fn picked(from: &Value, keys: &[&str]) -> Value {
    let fields = keys.iter().filter_map(|key| {
        let value = from.get(*key)?;
        Some((key.to_string(), value.clone()))
    });
    Value::Object(fields.collect())
}

fn without_secrets(value: Value) -> Value {
    match value {
        Value::String(text) => hide_secrets(&text).into(),
        Value::Array(list) => list.into_iter().map(without_secrets).collect(),
        Value::Object(fields) => {
            let fields = fields.into_iter();
            Value::Object(
                fields
                    .map(|(key, value)| (key, without_secrets(value)))
                    .collect(),
            )
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// Hidden places are refused, and other temporary folders are hidden.
    fn visible_folder() -> tempfile::TempDir {
        tempfile::Builder::new().prefix("tools").tempdir().unwrap()
    }

    fn place(root: &std::path::Path) -> Place {
        let home = root.canonicalize().unwrap().to_string_lossy().into_owned();
        for folder in [
            "a.uncut",
            "b.uncut/graphics",
            "b.uncut/agent",
            "Library/c.uncut",
        ] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let project = r#"{"name":"B","canvas":{"fps":30},"master":{"grade":"warm"},"tracks":[{"id":"v","kind":"video","role":"main","items":[{"type":"clip"},{"type":"clip"},null]}],"media":[]}"#;
        for folder in ["a.uncut", "b.uncut", "Library/c.uncut"] {
            fs::write(root.join(folder).join("project.json"), project).unwrap();
        }
        let brief = r#"{"film":"Launch","notes":"private","hardLines":["key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789"]}"#;
        fs::write(root.join("b.uncut/brief.json"), brief).unwrap();
        fs::write(root.join("b.uncut/graphics/title.js"), "export default 1").unwrap();
        fs::write(root.join("b.uncut/agent/chat.json"), "{}").unwrap();
        Place {
            project: posix::join(&home, "a.uncut"),
            data_folder: posix::join(&home, "data"),
            home,
            is_only_here: false,
        }
    }

    #[test]
    fn another_project_shows_its_outline_without_secrets() {
        let root = visible_folder();
        let here = place(root.path());
        let found = look("b", None, &here).unwrap();
        assert_eq!(found["tracks"][0]["types"], json!({ "clip": 2 }));
        assert_eq!(
            found["graphics"],
            json!([{ "name": "title.js", "bytes": 16 }])
        );
        assert!(found["brief"].get("notes").is_none());
        assert!(!found.to_string().contains("abcdefghijklmnop"), "{found}");
        let one = look("~/b.uncut", Some("title.js"), &here).unwrap();
        assert_eq!(one["source"], "export default 1");
    }

    #[test]
    fn this_project_hidden_places_and_links_out_are_refused() {
        let root = visible_folder();
        let here = place(root.path());
        for closed in ["a", "~/Library/c.uncut", "../b.uncut", "gone"] {
            assert!(look(closed, None, &here).is_err(), "{closed}");
        }
        let link = root.path().join("b.uncut/graphics/chat.json");
        symlink(root.path().join("b.uncut/agent/chat.json"), link).unwrap();
        for closed in ["chat.json", "../project.json", "gone.js", "title.txt"] {
            assert!(look("b", Some(closed), &here).is_err(), "{closed}");
        }
        let large = vec![b'a'; LARGEST_GRAPHIC as usize + 1];
        fs::write(root.path().join("b.uncut/graphics/large.js"), large).unwrap();
        let refused = look("b", Some("large.js"), &here).unwrap_err();
        assert!(refused.contains("65537 bytes"), "{refused}");
    }
}
