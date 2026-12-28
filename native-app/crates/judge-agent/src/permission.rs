//! The family `agent.permission`: what the rules say to a tool's call, a text with secrets, the
//! folders of a message and Claude Code's settings.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use uncut_agent::permissions::{
    Access, Card, Decision, Folders, Scope, decide, hide_secrets, named_folders, session_settings,
};

use crate::disk::FakeDisk;

#[derive(Deserialize)]
#[serde(tag = "fn", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Question {
    Decide {
        tool: String,
        input: Value,
        scope: Box<OwnScope>,
        disk: String,
    },
    HideSecrets {
        text: String,
    },
    NamedFolders {
        text: String,
        project: String,
        home: String,
        disk: String,
    },
    Settings {
        access: Access,
        projects: Vec<String>,
        claude_folders: Vec<String>,
        data_folder: Option<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnScope {
    access: Access,
    project: String,
    home: String,
    roots: Vec<String>,
    sanctioned: Vec<String>,
    candidates: Vec<String>,
    grants: HashSet<String>,
    web_used: bool,
    tainted: Vec<String>,
    claude_folders: Vec<String>,
    data_folder: Option<String>,
}

pub fn answer(input: &Value, disks: &HashMap<String, FakeDisk>) -> Result<Value> {
    let disk = |name: &str| disks.get(name).with_context(|| format!("no disk {name}"));
    Ok(match Question::deserialize(input)? {
        Question::Decide {
            tool,
            input,
            scope,
            disk: name,
        } => {
            let scope = Scope {
                access: scope.access,
                project: &scope.project,
                home: &scope.home,
                roots: &scope.roots,
                sanctioned: &scope.sanctioned,
                candidates: &scope.candidates,
                grants: &scope.grants,
                is_web_used: scope.web_used,
                tainted: &scope.tainted,
                claude_folders: &scope.claude_folders,
                data_folder: scope.data_folder.as_deref(),
                disk: disk(&name)?,
                is_film_media: &|_| false,
            };
            decision(decide(&tool, &input, &scope))
        }
        Question::HideSecrets { text } => json!(hide_secrets(&text)),
        Question::NamedFolders {
            text,
            project,
            home,
            disk: name,
        } => {
            let folders = named_folders(&text, &project, &home, disk(&name)?);
            let shown = folders.into_iter().map(|it| {
                let named = if it.is_by_file { "file" } else { "folder" };
                object([
                    ("dir", Some(json!(it.folder))),
                    ("named", Some(json!(named))),
                    ("problem", it.problem.map(Value::from)),
                ])
            });
            shown.collect()
        }
        Question::Settings {
            access,
            projects,
            claude_folders,
            data_folder,
        } => {
            let folders = Folders {
                projects: &projects,
                data: data_folder.as_deref(),
                claude: &claude_folders,
            };
            session_settings(access, folders)
        }
    })
}

fn decision(decision: Decision) -> Value {
    match decision {
        Decision::Allow { input } => {
            object([("kind", Some(json!("allow"))), ("updatedInput", input)])
        }
        Decision::Deny(message) => json!({ "kind": "deny", "message": message }),
        Decision::Ask(Card {
            title,
            target,
            why,
            grant,
            turn_key,
            input,
        }) => object([
            ("kind", Some(json!("ask"))),
            ("title", Some(json!(title))),
            ("target", Some(json!(target))),
            ("why", why.map(Value::from)),
            ("grant", grant.map(Value::from)),
            ("turnKey", turn_key.map(Value::from)),
            ("updatedInput", input),
        ]),
    }
}

fn object<const COUNT: usize>(fields: [(&str, Option<Value>); COUNT]) -> Value {
    let fields = fields.into_iter();
    let given = fields.filter_map(|(key, value)| Some((key.to_string(), value?)));
    Value::Object(given.collect::<Map<_, _>>())
}
