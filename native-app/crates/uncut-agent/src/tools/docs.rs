//! `docs_read`: what an agent has to know of one area, read when it works there and kept out of
//! every conversation until then.

use super::arguments::{given, text};
use super::{Arguments, Call, ToolAnswer};

struct Topic {
    name: &'static str,
    summary: &'static str,
    body: &'static str,
}

macro_rules! topic {
    ($name:literal, $summary:literal) => {
        Topic {
            name: $name,
            summary: $summary,
            body: include_str!(concat!("../../assets/docs/", $name, ".txt")),
        }
    };
}

const TOPICS: [Topic; 8] = [
    topic!("edits", "every timeline_edit op's fields and rules"),
    topic!(
        "production",
        "brand, brief, storyboard, build, sound, critic; skills; styles from a reference"
    ),
    topic!("text", "text items, looks, style fields, animations"),
    topic!(
        "picture",
        "backgrounds, clip boxes and keys, transitions, looks, effects, shaders, what the preview draws"
    ),
    topic!(
        "sound",
        "volume, fades, mixer, track effects, ducking, limiter, loudness, music"
    ),
    topic!(
        "components",
        "end cards, follow cards, steps, terminals, charts, device frames"
    ),
    topic!(
        "graphics",
        "graphic_write, the nodes and motion of a scene script, project media in graphics, generate_media"
    ),
    topic!(
        "footage",
        "import, scanning, takes, transcripts, captions, subtitles, recording"
    ),
];

/// How a scene script is written.
pub fn graphics_guide() -> &'static str {
    include_str!("../../assets/docs/graphics.txt")
}

pub async fn read(call: Call) -> ToolAnswer {
    topic_of(&call.arguments).map_or_else(ToolAnswer::refused, ToolAnswer::text)
}

fn topic_of(arguments: &Arguments) -> Result<&'static str, String> {
    if given(arguments, "library").is_some() {
        return Err("There are no libraries to load: everything a graphic imports comes from \"uncut\". docs_read graphics lists it.".into());
    }
    let asked = text(arguments, "topic");
    let topic = TOPICS.iter().find(|topic| Some(topic.name) == asked);
    topic.map(|topic| topic.body).ok_or_else(|| {
        let topics = TOPICS.map(|topic| format!("{} ({})", topic.name, topic.summary));
        format!("topic must be one of: {}.", topics.join("; "))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn asked(arguments: Value) -> Result<&'static str, String> {
        topic_of(arguments.as_object().unwrap())
    }

    #[test]
    fn every_topic_of_the_tool_can_be_read() {
        let tools = crate::tools::listed();
        let docs = tools
            .iter()
            .find(|tool| tool["name"] == "docs_read")
            .unwrap();
        let topics = &docs["inputSchema"]["properties"]["topic"]["enum"];
        let names: Vec<_> = TOPICS.iter().map(|topic| topic.name).collect();
        assert_eq!(*topics, json!(names));
        for name in names {
            assert!(
                asked(json!({ "topic": name })).unwrap().len() > 2000,
                "{name}"
            );
        }
    }

    #[test]
    fn a_wrong_topic_is_told_the_others() {
        let refusal = asked(json!({ "topic": "html" })).unwrap_err();
        assert!(refusal.starts_with("topic must be one of: edits (every"));
        assert!(asked(json!({ "topic": "graphics", "library": "motion" })).is_err());
    }
}
