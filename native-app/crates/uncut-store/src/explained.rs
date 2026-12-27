//! What is wrong in `project.json`, and where, in words for people.

use serde_json::Value;
use uncut_compat::json;
use uncut_model::Problem;

const SECONDS_IN_MINUTE: f64 = 60.0;

/// "The clip "Boat" at 0:12 on the track "Main": its duration must be a number." The value is the
/// file as it was read, or nothing when it isn't JSON.
pub fn explain(project: &Value, problem: &Problem) -> String {
    if problem.code == "json" {
        return explain_unreadable(&problem.message);
    }
    let Place { name, field } = place(project, &problem.path);
    let says = match problem.code {
        "schema" | "params" => in_words(&problem.message),
        _ => return format!("{}: {}.", capital(&name), problem.message),
    };
    match field {
        Some(field) => format!("{}: its {field} {says}.", capital(&name)),
        None => format!("{} {says}.", capital(&name)),
    }
}

/// serde's errors end with "at line 3 column 5".
fn explain_unreadable(message: &str) -> String {
    let line = message
        .rsplit_once(" at line ")
        .and_then(|(_, place)| place.split(' ').next());
    match line {
        _ if message.starts_with("EOF") => {
            "The project file ends in the middle: the rest of it is missing.".to_owned()
        }
        Some(line) => format!("The project file can't be read from line {line} on."),
        None => "The project file can't be read.".to_owned(),
    }
}

struct Place {
    name: String,
    field: Option<String>,
}

/// Paths name a thing in a list by its number or its id.
fn place(project: &Value, path: &str) -> Place {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let (name, used) = match parts.as_slice() {
        ["tracks", track, "items", item, ..] => {
            let track = found(&project["tracks"], track);
            let on = format!("on {}", named(track, "track"));
            let item = found(&track["items"], item);
            (format!("{} {on}", clip(project, item)), 4)
        }
        ["tracks", track, ..] => (named(found(&project["tracks"], track), "track"), 2),
        ["media", media, ..] => (named(found(&project["media"], media), "media"), 2),
        ["scenes", scene, ..] => (named(found(&project["scenes"], scene), "scene"), 2),
        ["sections", part, ..] => (named(found(&project["sections"], part), "section"), 2),
        ["sequences", one, ..] => (named(found(&project["sequences"], one), "sequence"), 2),
        _ => ("the project".to_owned(), 0),
    };
    let field = parts[used..].iter().rev();
    let field = field.map(|part| part.trim()).find(|part| !is_number(part));
    Place {
        name,
        field: field.map(spaced),
    }
}

fn found<'a>(list: &'a Value, which: &str) -> &'a Value {
    let by_number = which.parse::<usize>().ok().and_then(|at| list.get(at));
    let by_id = || {
        let mut all = list.as_array().into_iter().flatten();
        all.find(|one| one["id"] == which)
    };
    by_number.or_else(by_id).unwrap_or(&Value::Null)
}

fn named(thing: &Value, kind: &str) -> String {
    let name = ["name", "label", "id"].map(|key| thing[key].as_str());
    match name.into_iter().flatten().find(|name| !name.is_empty()) {
        Some(name) => format!("the {kind} \"{name}\""),
        None => format!("a {kind} without a name"),
    }
}

fn clip(project: &Value, item: &Value) -> String {
    let media = item["media"].as_str();
    let media = media.map(|media| found(&project["media"], media)["name"].clone());
    let media = media.unwrap_or_default();
    let names = [&item["name"], &item["text"], &media];
    let mut names = names.into_iter().filter_map(Value::as_str);
    let name = names.find(|name| !name.is_empty());
    let kind = item["type"].as_str();
    let what = match (name, kind) {
        (Some(name), _) => format!("the clip \"{name}\""),
        (None, Some(kind)) => format!("the {kind} clip"),
        (None, None) => "a clip".to_owned(),
    };
    match (item["start"].as_f64(), project["canvas"]["fps"].as_f64()) {
        (Some(start), Some(fps)) if fps > 0.0 => format!("{what} at {}", time(start / fps)),
        _ => what,
    }
}

fn time(seconds: f64) -> String {
    let seconds = seconds.max(0.0).floor();
    let minutes = (seconds / SECONDS_IN_MINUTE).floor();
    format!("{minutes}:{:02}", seconds % SECONDS_IN_MINUTE)
}

/// The words of the schema's checker, which talks to programmers.
fn in_words(message: &str) -> String {
    let quoted = |start: &str| {
        let rest = message.strip_prefix(start)?;
        Some(rest.trim_matches([' ', ':', '\'', '"']).to_owned())
    };
    if let Some(name) = quoted("must have required property") {
        return format!("has no {}", spaced(&name));
    }
    let unknown = [
        "must NOT have additional properties",
        "must NOT have unevaluated properties",
    ];
    if let Some(name) = unknown.iter().find_map(|start| quoted(start)) {
        return format!("has something Uncut doesn't know: \"{name}\"");
    }
    let of_type = [
        ("must be number", "must be a number"),
        ("must be integer", "must be a whole number"),
        ("must be string", "must be text"),
        ("must be boolean", "must be yes or no (true or false)"),
        ("must be array", "must be a list"),
        ("must be object", "must be a group of values"),
    ];
    if let Some((_, words)) = of_type.iter().find(|(told, _)| *told == message) {
        return (*words).to_owned();
    }
    let limits = [
        ("must be >= ", "must be at least "),
        ("must be <= ", "must be at most "),
        ("must be > ", "must be more than "),
        ("must be < ", "must be less than "),
    ];
    for (told, words) in limits {
        if let Some(limit) = message.strip_prefix(told) {
            return format!("{words}{limit}");
        }
    }
    if message == "must be equal to constant" {
        return "isn't one that this version of Uncut knows".to_owned();
    }
    match message.strip_prefix("must be equal to one of the allowed values") {
        Some(values) => format!("has a value Uncut doesn't know{values}"),
        None if message.starts_with("must match") => "isn't written the way Uncut reads it".into(),
        None => message.to_owned(),
    }
}

fn is_number(part: &str) -> bool {
    part.parse::<usize>().is_ok()
}

/// "fadeIn" is "fade in".
fn spaced(name: impl AsRef<str>) -> String {
    let mut words = String::new();
    for letter in name.as_ref().chars() {
        if letter.is_uppercase() {
            words.push(' ');
        }
        words.extend(letter.to_lowercase());
    }
    words
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    format!("{}{}", first.unwrap_or_default(), letters.as_str())
}

/// All problems in one sentence: the first, and how many more there are.
pub fn summary(text: &str, problems: &[Problem]) -> String {
    let project = json::parse(text).unwrap_or_default();
    let first = problems.first().map(|first| explain(&project, first));
    let first = first.unwrap_or_else(|| "The project file can't be read.".to_owned());
    match problems.len() {
        0 | 1 => first,
        2 => format!("{first} There is 1 more problem."),
        many => format!("{first} There are {} more problems.", many - 1),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::{Modules, validate_project};

    use super::*;

    fn told(change: impl FnOnce(&mut Value)) -> Vec<String> {
        let mut project = json!({
            "format": "uncut/0", "name": "Film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [{ "id": "m", "name": "boat.mp4", "kind": "video", "path": "media/boat.mp4" }],
            "tracks": [{
                "id": "main", "kind": "video", "role": "main", "name": "Main",
                "items": [{ "id": "a", "type": "clip", "media": "m", "duration": 30, "in": 0 }]
            }, {
                "id": "titles", "kind": "text", "name": "Titles",
                "items": [{ "id": "t", "type": "text", "text": "Day one", "start": 360, "duration": 30 }]
            }]
        });
        change(&mut project);
        let project = json::canonical(project);
        let problems = validate_project(&project, &Modules::default());
        problems.iter().map(|it| explain(&project, it)).collect()
    }

    #[test]
    fn a_problem_is_named_with_its_place() {
        let clip = "/tracks/1/items/0";
        let told_of_clip = |field: &str, value: Value| {
            told(|project| project.pointer_mut(clip).unwrap()[field] = value).remove(0)
        };
        assert_eq!(told(|_| ()), Vec::<String>::new());
        assert_eq!(
            told_of_clip("duration", "long".into()),
            "The clip \"Day one\" at 0:12 on the track \"Titles\": its duration must be a whole number."
        );
        let track = told(|project| project["tracks"][0]["role"] = "text".into());
        assert!(
            track[0].starts_with("The track \"Main\": its role "),
            "{track:?}"
        );
    }

    #[test]
    fn a_file_that_stops_halfway_says_so() {
        let of = |text: &str| {
            let error = json::parse(text).unwrap_err();
            summary(text, &[Problem::new("json", "/", error.to_string())])
        };
        let ends = "The project file ends in the middle: the rest of it is missing.";
        assert_eq!(of("{ \"format\": "), ends);
        assert_eq!(
            of("{\n nope }"),
            "The project file can't be read from line 2 on."
        );
    }
}
