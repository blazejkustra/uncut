//! The agents of a project as they are saved, also those that were closed.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uncut_compat::json;
use uncut_compat::pattern::Regex;
use uncut_protocol::agent::{AgentFocus, DEFAULT_AGENT};

use crate::focus;
use crate::js::{head, pattern_in_any_case};

/// As many agents as a project may have.
pub const COLOURS: [&str; 6] = [
    "#5b8def", "#3fb68b", "#d9a43b", "#b072d8", "#e0655b", "#4bb3c4",
];
const LONG_AGO: &str = "1970-01-01T00:00:00.000Z";
const LONGEST_NAME: usize = 40;

static COLOUR: LazyLock<Regex> = LazyLock::new(|| pattern_in_any_case("^#[0-9a-f]{6}$"));

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedAgent {
    pub id: String,
    pub name: String,
    pub focus: AgentFocus,
    pub colour: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_at: Option<String>,
}

impl SavedAgent {
    /// The agent every project has.
    pub fn first() -> Self {
        Self {
            id: DEFAULT_AGENT.to_string(),
            name: focus::name(AgentFocus::General).to_string(),
            focus: AgentFocus::General,
            colour: COLOURS[0].to_string(),
            created_at: LONG_AGO.to_string(),
            archived_at: None,
        }
    }

    fn read(value: &Value) -> Option<Self> {
        let text = |key: &str| value[key].as_str();
        let colour = text("colour").filter(|colour| COLOUR.is_match(colour));
        Some(Self {
            id: text("id")?.to_string(),
            name: head(text("name")?, LONGEST_NAME),
            focus: AgentFocus::deserialize(&value["focus"]).unwrap_or_default(),
            colour: colour.unwrap_or(COLOURS[0]).to_string(),
            created_at: text("createdAt").unwrap_or(LONG_AGO).to_string(),
            archived_at: text("archivedAt").map(str::to_string),
        })
    }
}

/// The saved list. The first agent is in it even when it never was saved.
pub fn read(list: Option<&str>) -> Vec<SavedAgent> {
    let list = list
        .and_then(|list| json::parse(list).ok())
        .unwrap_or_default();
    let mut agents: Vec<SavedAgent> = Vec::new();
    for agent in list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(SavedAgent::read)
    {
        if !agents.iter().any(|known| known.id == agent.id) {
            agents.push(agent);
        }
    }
    if !agents.iter().any(|agent| agent.id == DEFAULT_AGENT) {
        agents.insert(0, SavedAgent::first());
    }
    agents
}

pub fn write(agents: &[SavedAgent]) -> String {
    json::stringify(&serde_json::to_value(agents).unwrap_or_default())
}

/// A name no other agent of the project has: "Graphics", then "Graphics 2".
pub fn free_name(wanted: Option<&str>, focus: AgentFocus, taken: &[&str]) -> String {
    let wanted = wanted.map(str::trim).unwrap_or_default();
    let name = match head(wanted, LONGEST_NAME) {
        name if name.is_empty() => focus::name(focus).to_string(),
        name => name,
    };
    let numbered = (2..).map(|number| format!("{name} {number}"));
    let mut names = std::iter::once(name.clone()).chain(numbered);
    names
        .find(|name| !taken.contains(&name.as_str()))
        .unwrap_or(name)
}

pub fn free_colour(used: &[&str]) -> &'static str {
    COLOURS
        .into_iter()
        .find(|colour| !used.contains(colour))
        .unwrap_or(COLOURS[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_from_before_several_agents_has_one() {
        assert_eq!(read(None), [SavedAgent::first()]);
        assert_eq!(read(Some("nonsense")), [SavedAgent::first()]);
    }

    #[test]
    fn a_list_is_read_back() {
        let second = SavedAgent {
            id: "ag-1a2b3c".to_string(),
            focus: AgentFocus::Cuts,
            ..SavedAgent::first()
        };
        let agents = [SavedAgent::first(), second];
        assert_eq!(read(Some(&write(&agents))), agents);
    }

    #[test]
    fn a_taken_name_gets_a_number() {
        let name = |wanted, taken: &[&str]| free_name(wanted, AgentFocus::Cuts, taken);
        assert_eq!(name(None, &["Cuts", "Cuts 2"]), "Cuts 3");
        assert_eq!(name(Some(" Ana "), &["Cuts"]), "Ana");
    }
}
