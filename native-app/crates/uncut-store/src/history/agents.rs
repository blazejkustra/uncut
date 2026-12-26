use std::collections::HashMap;

use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use uncut_compat::json;

use super::{History, HistoryError, SET_META};

/// The agent of projects from before several agents. Its keys and turns don't name it.
pub const DEFAULT_AGENT_ID: &str = "ag-main";

const AGENT_LIST: &str = "agents";

const SAVE_TURN: &str = "INSERT INTO turns (id, ord, prompt, status, started_at, finished_at, start_revision, end_revision, data) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
    ON CONFLICT(id) DO UPDATE SET ord = excluded.ord, prompt = excluded.prompt, status = excluded.status, started_at = excluded.started_at,
    finished_at = excluded.finished_at, start_revision = COALESCE(excluded.start_revision, turns.start_revision),
    end_revision = COALESCE(excluded.end_revision, turns.end_revision), data = excluded.data";

/// A text kept for each agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AgentField {
    SessionId,
    PendingNote,
    /// When the current chat started.
    ThreadStart,
    /// The folder the conversation was saved from. Another folder means a copy or a move.
    SessionFolder,
    /// The numbers of the context meter, as JSON.
    Context,
    /// The message that waits for the running turn, as JSON.
    Queued,
}

impl AgentField {
    fn name(self) -> &'static str {
        match self {
            Self::SessionId => "sessionId",
            Self::PendingNote => "pendingNote",
            Self::ThreadStart => "threadStart",
            Self::SessionFolder => "sessionDir",
            Self::Context => "context",
            Self::Queued => "queued",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TurnRecord {
    pub id: String,
    pub prompt: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub start_revision: Option<i64>,
    pub end_revision: Option<i64>,
    /// The whole turn.
    pub data: Value,
}

/// What to save for one agent. Fields and turns that aren't named stay as they are.
#[derive(Clone, Debug)]
pub struct AgentChange {
    pub agent_id: String,
    /// None removes a field.
    pub fields: Vec<(AgentField, Option<String>)>,
    pub turns: Vec<TurnRecord>,
    /// Every turn of the project in order, when `turns` holds only some of them.
    pub order: Option<Vec<String>>,
    /// Every turn of this agent, unless it is the default one.
    pub turn_ids: Option<Vec<String>>,
}

impl AgentChange {
    pub fn new(agent_id: impl Into<String>) -> Self {
        Self {
            agent_id: agent_id.into(),
            fields: Vec::new(),
            turns: Vec::new(),
            order: None,
            turn_ids: None,
        }
    }

    fn meta(&self) -> Vec<(String, Option<String>)> {
        let mut meta: Vec<_> = self
            .fields
            .iter()
            .map(|(field, value)| {
                let value = value
                    .clone()
                    .filter(|value| *field != AgentField::PendingNote || !value.is_empty());
                (agent_key(&self.agent_id, field.name()), value)
            })
            .collect();
        if let Some(ids) = &self.turn_ids
            && self.agent_id != DEFAULT_AGENT_ID
        {
            let ids: Value = ids.iter().map(String::as_str).collect();
            meta.push((
                agent_key(&self.agent_id, "turns"),
                Some(json::stringify(&ids)),
            ));
        }
        meta
    }

    fn place_of(&self, index: usize, turn: &TurnRecord) -> usize {
        self.order
            .as_ref()
            .and_then(|order| order.iter().rposition(|id| *id == turn.id))
            .unwrap_or(index)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentRecord {
    pub fields: HashMap<AgentField, String>,
    pub turns: Vec<Value>,
}

fn agent_key(agent_id: &str, name: &str) -> String {
    if agent_id == DEFAULT_AGENT_ID {
        format!("agent.{name}")
    } else {
        format!("agent.{agent_id}.{name}")
    }
}

impl History {
    pub fn agent(&self, agent_id: &str) -> Result<AgentRecord, HistoryError> {
        let all = [
            AgentField::SessionId,
            AgentField::PendingNote,
            AgentField::ThreadStart,
            AgentField::SessionFolder,
            AgentField::Context,
            AgentField::Queued,
        ];
        let fields = all
            .into_iter()
            .filter_map(|field| {
                let value = self.meta.get(&agent_key(agent_id, field.name()))?;
                Some((field, value.clone()))
            })
            .collect();
        let owners = self.turn_owners();
        let turns = self
            .turns()?
            .into_iter()
            .filter(|turn| owner_of(turn, &owners) == agent_id)
            .map(|turn| signed(turn, agent_id))
            .collect();
        Ok(AgentRecord { fields, turns })
    }

    fn turns(&self) -> Result<Vec<Value>, HistoryError> {
        let texts: Vec<String> = self
            .db
            .prepare_cached("SELECT data FROM turns ORDER BY ord")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(texts
            .iter()
            .filter_map(|text| json::parse(text).ok())
            .collect())
    }

    /// The agent that made a turn. An unknown turn is the default agent's.
    pub fn turn_agent(&self, turn_id: &str) -> Result<String, HistoryError> {
        if let Some(owner) = self.turn_owners().remove(turn_id) {
            return Ok(owner);
        }
        let data: Option<String> = self
            .db
            .prepare_cached("SELECT data FROM turns WHERE id = ?")?
            .query_row([turn_id], |row| row.get(0))
            .optional()?;
        let agent = match data {
            Some(data) => json::parse(&data)?["agentId"].as_str().map(str::to_string),
            None => None,
        };
        Ok(agent.unwrap_or_else(|| DEFAULT_AGENT_ID.to_string()))
    }

    /// Who made each turn of the agents beside the default one. This wins over the turn's own data,
    /// because old versions of Uncut save a turn without its agent.
    fn turn_owners(&self) -> HashMap<String, String> {
        let mut owners = HashMap::new();
        for (key, value) in &self.meta {
            let agent = key
                .strip_prefix("agent.")
                .and_then(|key| key.strip_suffix(".turns"))
                .filter(|agent| !agent.is_empty());
            let Some(agent) = agent else { continue };
            let turns: Vec<Value> = serde_json::from_str(value).unwrap_or_default();
            for turn in turns.iter().filter_map(Value::as_str) {
                owners.insert(turn.to_string(), agent.to_string());
            }
        }
        owners
    }

    /// The project's agents as JSON. None: only the default one.
    pub fn agent_list(&self) -> Option<&str> {
        self.meta.get(AGENT_LIST).map(String::as_str)
    }

    pub fn save_agent_list(&mut self, list: &str) -> Result<(), HistoryError> {
        self.write(|history| {
            history.db.execute(SET_META, [AGENT_LIST, list])?;
            Ok(())
        })?;
        self.meta.insert(AGENT_LIST.to_string(), list.to_string());
        Ok(())
    }

    pub fn save_agent(&mut self, change: &AgentChange) -> Result<(), HistoryError> {
        let meta = change.meta();
        self.write(|history| {
            history.save_turns(change)?;
            history.save_meta(&meta)
        })?;
        for (key, value) in meta {
            match value {
                Some(value) => self.meta.insert(key, value),
                None => self.meta.shift_remove(&key),
            };
        }
        Ok(())
    }

    fn save_turns(&self, change: &AgentChange) -> Result<(), HistoryError> {
        for (index, turn) in change.turns.iter().enumerate() {
            self.db.prepare_cached(SAVE_TURN)?.execute(params![
                turn.id,
                change.place_of(index, turn) as i64,
                turn.prompt,
                turn.status,
                turn.started_at,
                turn.finished_at,
                turn.start_revision,
                turn.end_revision,
                json::stringify(&turn.data),
            ])?;
        }
        Ok(())
    }

    fn save_meta(&self, meta: &[(String, Option<String>)]) -> Result<(), HistoryError> {
        for (key, value) in meta {
            match value {
                Some(value) => self.db.execute(SET_META, [key, value])?,
                None => self.db.execute("DELETE FROM meta WHERE key = ?", [key])?,
            };
        }
        Ok(())
    }
}

fn owner_of<'a>(turn: &'a Value, owners: &'a HashMap<String, String>) -> &'a str {
    turn["id"]
        .as_str()
        .and_then(|id| owners.get(id))
        .map(String::as_str)
        .or_else(|| turn["agentId"].as_str())
        .unwrap_or(DEFAULT_AGENT_ID)
}

fn signed(mut turn: Value, agent_id: &str) -> Value {
    if agent_id != DEFAULT_AGENT_ID
        && let Some(turn) = turn.as_object_mut()
    {
        json::insert(turn, "agentId", agent_id.into());
    }
    turn
}
