//! How a tool call reads in the chat: what was done, and what is being done now.

mod own;
mod uncut;

use regex::Captures;
use serde_json::{Map, Value};
use uncut_compat::text::utf16_len;

use crate::js::{head, patterns};

patterns! {
    STARTED_FIELD = concat!(
        r#""(name|topic|summary|path|media|source|device|kind|generator|query|mode|id|folder|"#,
        r#"panel|question|file|kit|url|command|file_path|pattern|description)""#,
        r#"\s*:\s*"((?:[^"\\]|\\.){0,200})""#,
    );
}

/// Whose tool it is and where the agent works.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around<'a> {
    /// The plugin that has the tool.
    pub plugin: Option<&'a str>,
    /// The project's folder.
    pub project: &'a str,
    pub home: &'a str,
}

/// "Read the timeline", or the edit's own summary.
pub fn done(tool: &str, input: &Value, around: Around<'_>) -> String {
    let input = Input(input);
    own::label(tool, input, around)
        .or_else(|| uncut::label(tool, input))
        .unwrap_or_else(|| match around.plugin {
            Some(plugin) => format!("Used {tool} from {plugin}"),
            None => format!("Used {tool}"),
        })
}

/// "Reading the timeline". The input may be the fields that have arrived so far.
pub fn doing(tool: &str, input: &Value, around: Around<'_>) -> String {
    if let Some(label) = uncut::doing(tool, Input(input)) {
        return label;
    }
    let past = done(tool, input, around);
    let present = PRESENT
        .iter()
        .find_map(|(from, to)| Some((to, past.strip_prefix(from)?)));
    match present {
        Some((verb, rest)) => format!("{verb}{rest}"),
        None => past,
    }
}

/// The texts of a call's input that has only partly arrived, each once its closing quote is there.
pub fn arrived_fields(json: &str) -> Value {
    let mut fields = Map::new();
    for found in STARTED_FIELD.captures_iter(json) {
        let Some((name, value)) = field(&found) else {
            continue;
        };
        fields.entry(name).or_insert(value);
    }
    Value::Object(fields)
}

fn field(found: &Captures<'_>) -> Option<(String, Value)> {
    let text = format!("\"{}\"", found.get(2)?.as_str());
    let text: String = serde_json::from_str(&text).ok()?;
    Some((found.get(1)?.as_str().to_string(), text.into()))
}

/// The input of a call. What has the wrong type counts as missing.
#[derive(Clone, Copy)]
struct Input<'a>(&'a Value);

impl<'a> Input<'a> {
    fn text(self, name: &str) -> Option<&'a str> {
        self.0.get(name)?.as_str()
    }

    /// Without the space around it, or none when nothing is left.
    fn words(self, name: &str) -> Option<&'a str> {
        self.text(name)
            .map(uncut_compat::text::trim)
            .filter(|text| !text.is_empty())
    }

    fn number(self, name: &str) -> Option<f64> {
        self.0.get(name)?.as_f64()
    }

    fn is_on(self, name: &str) -> bool {
        self.0.get(name) == Some(&Value::Bool(true))
    }

    fn list(self, name: &str) -> &'a [Value] {
        let list = self.0.get(name).and_then(Value::as_array);
        list.map(Vec::as_slice).unwrap_or_default()
    }

    fn texts(self, name: &str) -> Vec<&'a str> {
        self.list(name).iter().filter_map(Value::as_str).collect()
    }

    fn inside(self, name: &str) -> Input<'a> {
        Input(self.0.get(name).unwrap_or(&Value::Null))
    }
}

/// The text, or its beginning and "…" when it is longer than `length`.
fn clip(text: &str, length: usize) -> String {
    if utf16_len(text) > length {
        head(text, length - 1) + "…"
    } else {
        text.to_string()
    }
}

const PRESENT: [(&str, &str); 42] = [
    ("Asked to ", "Asking to "),
    ("Asked: ", "Asking: "),
    ("Asked ", "Asking "),
    ("Wrote ", "Writing "),
    ("Exported ", "Exporting "),
    ("Proposed ", "Proposing "),
    ("Reviewed ", "Reviewing "),
    ("Put ", "Putting "),
    ("Looked at ", "Looking at "),
    ("Looked over ", "Looking over "),
    ("Looked for ", "Looking for "),
    ("Looked through ", "Looking through "),
    ("Found ", "Finding "),
    ("Read ", "Reading "),
    ("Imported ", "Importing "),
    ("Analysed ", "Analysing "),
    ("Transcribed ", "Transcribing "),
    ("Measured ", "Measuring "),
    ("Compared ", "Comparing "),
    ("Scored ", "Scoring "),
    ("Ranked ", "Ranking "),
    ("Planned ", "Planning "),
    ("Cut ", "Cutting "),
    ("Made ", "Making "),
    ("Saved ", "Saving "),
    ("Generated ", "Generating "),
    ("Checked ", "Checking "),
    ("Searched ", "Searching "),
    ("Added ", "Adding "),
    ("Moved ", "Moving "),
    ("Removed ", "Removing "),
    ("Selected ", "Selecting "),
    ("Opened ", "Opening "),
    ("Pointed ", "Pointing "),
    ("Used ", "Using "),
    ("Ran ", "Running "),
    ("Started ", "Starting "),
    ("Edited ", "Editing "),
    ("Updated ", "Updating "),
    ("Listed ", "Listing "),
    ("Stopped ", "Stopping "),
    ("Downloaded ", "Downloading "),
];
