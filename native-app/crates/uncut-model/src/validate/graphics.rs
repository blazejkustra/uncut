//! The graphics of a project are scripts. The schema both apps share only knows the TypeScript app's,
//! which are pages. Old ones stay valid, so that a project opens and says what they are.

use serde_json::Value;

use super::parse_embedded;

const SOURCE: &str = "/$defs/item/oneOf/3/properties/src/pattern";
const PAGE: &str = r"^graphics/[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.html$";
const SCRIPT: &str = r"^graphics/[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.js$";
const EITHER: &str = r"^graphics/[A-Za-z0-9][A-Za-z0-9._-]{0,80}\.(html|js)$";

/// project.schema.json, which takes scripts too.
pub(super) fn project_schema() -> Value {
    let mut schema = parse_embedded(include_str!(
        "../../../../../spec/schema/project.schema.json"
    ));
    let pattern = schema
        .pointer_mut(SOURCE)
        .filter(|pattern| **pattern == PAGE)
        .expect("project.schema.json says which files a graphic may be");
    *pattern = EITHER.into();
    schema
}

/// What a refused file should have been: the words of the TypeScript app, except for a script.
pub(super) fn told(message: String, refused: Option<&Value>) -> String {
    if !message.contains(EITHER) {
        return message;
    }
    let is_script = refused
        .and_then(Value::as_str)
        .is_some_and(|name| name.ends_with(".js"));
    message.replace(EITHER, if is_script { SCRIPT } else { PAGE })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::module::Modules;
    use crate::validate::validate_project;

    fn problems_with(src: &str) -> String {
        let graphic =
            json!({ "id": "a", "type": "graphic", "src": src, "start": 0, "duration": 30 });
        let project = json!({
            "format": "uncut/0",
            "name": "film",
            "canvas": { "width": 1920, "height": 1080, "fps": 30 },
            "media": [],
            "tracks": [
                { "id": "over", "kind": "video", "name": "Over", "items": [graphic] },
                { "id": "main", "kind": "video", "role": "main", "name": "Main", "items": [] },
            ],
        });
        let problems = validate_project(&project, &Modules::default());
        let messages = problems.into_iter().map(|problem| problem.message);
        messages.collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn a_graphic_is_a_script_and_may_be_an_old_page() {
        assert_eq!(problems_with("graphics/title.js"), "");
        assert_eq!(problems_with("graphics/title.html"), "");
    }

    #[test]
    fn a_file_that_no_graphic_can_be_is_told_what_it_should_be() {
        for name in ["graphics/a/b.js", "../a.js", "graphics/.a.js"] {
            assert!(problems_with(name).contains(r"\.js$"), "{name}");
        }
        assert!(problems_with("graphics/a/b.html").contains(r"\.html$"));
    }
}
