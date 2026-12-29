use serde_json::Value;
use uncut_compat::{json, text::utf16_len};
use uncut_core::edit::USER;

use crate::history::DEFAULT_AGENT_ID;

const MAX_NAME_LENGTH: usize = 40;

/// The names of a project's agents, by id.
pub(super) struct Authors(Vec<(String, String)>);

impl Authors {
    /// From the list the history keeps. The default agent is always there.
    pub fn read(list: Option<&str>) -> Self {
        let list = list.and_then(|list| json::parse(list).ok());
        let stored = list.iter().filter_map(Value::as_array).flatten();
        let named = stored.filter_map(|agent| {
            let text = |key: &str| agent.get(key).and_then(Value::as_str);
            Some((text("id")?.to_owned(), shortened(text("name")?)))
        });
        let default = (DEFAULT_AGENT_ID.to_owned(), "Editor".to_owned());
        Self(named.chain([default]).collect())
    }

    pub fn words<'a>(&'a self, author: &'a str) -> &'a str {
        match author {
            USER => "the user",
            "agent" => "the agent",
            id => {
                let named = self.0.iter().find(|(known, _)| known == id);
                named.map_or(id, |(_, name)| name)
            }
        }
    }
}

fn shortened(name: &str) -> String {
    let mut short = String::new();
    for character in name.chars() {
        if utf16_len(&short) + character.len_utf16() > MAX_NAME_LENGTH {
            break;
        }
        short.push(character);
    }
    short
}
