//! Who works on the project. This program has it from the first call of a while of work until the
//! last one, and every call finds out anew.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use uncut_agent::tools::ToolAnswer;
use uncut_protocol::{Client, Nothing, ProjectAt, ProjectClose, ProjectOpen, Refusal, call as ask};

use super::super::project::{self, project_asked_for};
use super::super::{answer, arguments_of, tool_answer};
use super::words;
use crate::Asks;
use crate::service::{Core, LocalClient};

const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(100);

pub(super) struct Owner {
    core: Arc<Core>,
    allowed: Vec<Asks>,
    /// The project of the command line: no other is opened.
    fixed: Option<PathBuf>,
    /// Read by every call that works on the project here, so that it stays while one does.
    chosen: RwLock<Option<PathBuf>>,
}

impl Owner {
    pub fn new(core: &Arc<Core>, project: Option<PathBuf>, allowed: Vec<Asks>) -> Arc<Self> {
        Arc::new(Self {
            core: Arc::clone(core),
            allowed,
            chosen: RwLock::new(project.clone()),
            fixed: project,
        })
    }

    pub async fn answer(&self, message: Value) -> Option<Value> {
        match message["method"].as_str() {
            Some("initialize") => {
                let mut hello = answer(Arc::clone(&self.core), message).await?;
                hello["result"]["instructions"] = words::instructions(&self.allowed).into();
                Some(hello)
            }
            Some("tools/call") if message.get("id").is_some() => {
                let id = message["id"].clone();
                let answered = match project_asked_for(&message) {
                    Some(path) => self.open(&path, &message).await,
                    None => self.work(message).await,
                };
                Some(answered.unwrap_or_else(|why| tool_answer(&id, &why, true)))
            }
            _ => answer(Arc::clone(&self.core), message).await,
        }
    }

    async fn work(&self, message: Value) -> Result<Value, String> {
        let _here = self.hold().await?;
        let answered = answer(Arc::clone(&self.core), message).await;
        answered.ok_or_else(|| words::CLOSING.to_string())
    }

    /// Has the project open here until what this gives is dropped.
    async fn hold(&self) -> Result<RwLockReadGuard<'_, Option<PathBuf>>, String> {
        let chosen = self.chosen.read().await;
        if self.core.shown.folder().is_some() {
            return Ok(chosen);
        }
        drop(chosen);
        let chosen = self.chosen.write().await;
        if self.core.shown.folder().is_none() {
            let folder = chosen.as_deref().ok_or(words::NO_PROJECT)?;
            self.take(folder).await?;
        }
        Ok(RwLockWriteGuard::downgrade(chosen))
    }

    async fn take(&self, folder: &Path) -> Result<(), String> {
        let at = ProjectAt {
            dir: folder.display().to_string(),
        };
        let opened = ask::<ProjectOpen>(&self.client(), at).await;
        opened
            .map(drop)
            .map_err(|refusal| words::not_opened(folder, &refusal))
    }

    fn client(&self) -> Arc<dyn Client> {
        Arc::new(LocalClient::new(Arc::clone(&self.core)))
    }

    /// `project_open`: another project, or a new one of a folder with footage.
    async fn open(&self, path: &Path, message: &Value) -> Result<Value, String> {
        let id = &message["id"];
        let folder = path.canonicalize().map_err(|_| words::no_folder(path))?;
        if let Some(fixed) = &self.fixed
            && fixed.canonicalize().ok().as_ref() != Some(&folder)
        {
            return Err(words::fixed(fixed));
        }
        let Ok(mut chosen) = self.chosen.try_write() else {
            return Err(words::AT_WORK.to_string());
        };
        let is_open = self.core.shown.folder().as_ref() == Some(&folder);
        if !is_open && self.core.shown.folder().is_some() {
            if self.has_jobs() {
                return Err(words::AT_WORK.to_string());
            }
            self.let_go().await;
        }
        if !is_project(&folder) {
            *chosen = None;
            let answer = self.make_of_footage(message).await;
            chosen.clone_from(&self.core.shown.folder());
            return Ok(answer);
        }
        if !is_open {
            self.take(&folder).await?;
        }
        let opened = format!("Project opened at {}.", folder.display());
        *chosen = Some(folder);
        Ok(tool_answer(id, &opened, false))
    }

    async fn make_of_footage(&self, message: &Value) -> Value {
        let mut params = message["params"].clone();
        let arguments: Map<String, Value> = arguments_of(&mut params);
        let made: ToolAnswer = project::open(&self.core, &arguments).await;
        serde_json::json!({ "jsonrpc": "2.0", "id": message["id"], "result": made.to_value() })
    }

    /// Lets go of the project once the work on it is over, or as soon as somebody else wants it.
    pub async fn look_after(self: Arc<Self>) {
        loop {
            tokio::time::sleep(LOOKS_AGAIN_AFTER).await;
            let Some(folder) = self.core.shown.folder() else {
                continue;
            };
            let Ok(_nobody_works) = self.chosen.try_write() else {
                continue;
            };
            let is_over = uncut_store::is_wanted(&folder)
                || !self.core.agents.agents.is_outside_at_work().await;
            if is_over && !self.has_jobs() {
                self.let_go().await;
            }
        }
    }

    async fn let_go(&self) {
        self.core.agents.agents.end_outside_work().await;
        let closed: Result<(), Refusal> = ask::<ProjectClose>(&self.client(), Nothing {}).await;
        if let Err(refusal) = closed {
            tracing::warn!("the project can't be closed: {}", refusal.message);
        }
    }

    fn has_jobs(&self) -> bool {
        self.core.has_jobs()
    }
}

fn is_project(folder: &Path) -> bool {
    let ending = folder.extension();
    ending.is_some_and(|it| it.eq_ignore_ascii_case("uncut"))
        || folder.join("project.json").is_file()
}
