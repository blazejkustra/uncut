//! Who works on the project. This program has it from the first call of a while of work until the
//! last one, and every call finds out anew.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Map, Value};
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use tokio::time::timeout;
use uncut_agent::tools::only_looks;
use uncut_model::is_same_folder;
use uncut_protocol::{Client, Nothing, ProjectAt, ProjectClose, ProjectOpen, Refusal, call as ask};
use uncut_store::Reason;

use super::super::project::{self, project_asked_for};
use super::super::route::asks_how_far;
use super::super::{Forward, answer, arguments_of, result_of, tool_answer};
use super::app::{Answered, App};
use super::words;
use crate::Asks;
use crate::service::{Core, LocalClient};

const READ: &str = "project_read";
const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(100);

/// For what looks at the project between calls.
const TIME_TO_CHOOSE: Duration = Duration::from_secs(1);

/// How often a call looks again when the project changes hands under it.
const CHANGES_OF_HANDS: usize = 5;

pub(super) struct Owner {
    core: Arc<Core>,
    app: App,
    allowed: Vec<Asks>,
    /// The project of the command line: no other is opened.
    fixed: Option<PathBuf>,
    /// Read by every call that works on the project here, so that it stays while one does.
    chosen: RwLock<Option<PathBuf>>,
    /// The project was chosen and wasn't open here since.
    is_new_choice: AtomicBool,
    /// The agent opened no project, so it works on the one that it read last of those that the user
    /// had in front in the app.
    follows_app: AtomicBool,
}

enum Held<'a> {
    /// Until this is dropped.
    Here(RwLockReadGuard<'a, Option<PathBuf>>),
    Elsewhere(PathBuf),
}

impl Owner {
    pub fn new(core: &Arc<Core>, project: Option<PathBuf>, allowed: Vec<Asks>) -> Arc<Self> {
        Arc::new(Self {
            app: App::new(&core.data_folder),
            core: Arc::clone(core),
            allowed,
            chosen: RwLock::new(project.clone()),
            follows_app: AtomicBool::new(project.is_none()),
            fixed: project,
            is_new_choice: AtomicBool::new(true),
        })
    }

    pub fn answers(self: &Arc<Self>) -> Forward {
        let owner = Arc::clone(self);
        Arc::new(move |message| {
            let owner = Arc::clone(&owner);
            Box::pin(async move { owner.answer(message).await })
        })
    }

    async fn answer(&self, message: Value) -> Option<Value> {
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
            _ if asks_how_far(&message) && self.core.shown.is_empty() => {
                let folder = self.chosen.read().await.clone()?;
                match self.app.ask(&folder, &message).await {
                    Ok(Answered::Here(answer)) => Some(answer),
                    _ => None,
                }
            }
            _ => answer(Arc::clone(&self.core), message).await,
        }
    }

    async fn work(&self, message: Value) -> Result<Value, String> {
        if self.follows_app.load(Ordering::Relaxed)
            && let Some(in_front) = self.app.project_in_front().await
        {
            let tool = message["params"]["name"].as_str().unwrap_or_default();
            self.settle(tool, in_front).await?;
        }
        let mut folder = None;
        for _ in 0..CHANGES_OF_HANDS {
            match self.hold().await? {
                Held::Here(_until_answered) => {
                    let answered = answer(Arc::clone(&self.core), message).await;
                    return answered.ok_or_else(|| words::CLOSING.to_string());
                }
                Held::Elsewhere(there) => {
                    if let Answered::Here(answer) = self.app.ask(&there, &message).await? {
                        return Ok(answer);
                    }
                    folder = Some(there);
                }
            }
            tokio::time::sleep(LOOKS_AGAIN_AFTER).await;
        }
        Err(words::no_answer(&folder.unwrap_or_default()))
    }

    /// The agent goes over to another project by reading it. Until then it can look at the one that
    /// it read last, and changes neither.
    async fn settle(&self, tool: &str, in_front: PathBuf) -> Result<(), String> {
        let known = self.chosen.read().await.clone();
        let is_known = known
            .as_deref()
            .map(|known| is_same_folder(known, &in_front));
        match is_known {
            Some(true) => return Ok(()),
            Some(false) if tool != READ && only_looks(tool) => return Ok(()),
            _ if !only_looks(tool) => return Err(words::not_read(&in_front, known.as_deref())),
            _ => {}
        }
        let mut chosen = self.free_to_choose().await?;
        if self.core.shown.folder().is_some() {
            self.let_go_for_another().await?;
        }
        *chosen = Some(in_front);
        Ok(())
    }

    async fn free_to_choose(&self) -> Result<RwLockWriteGuard<'_, Option<PathBuf>>, String> {
        let chosen = timeout(TIME_TO_CHOOSE, self.chosen.write()).await;
        chosen.map_err(|_| words::AT_WORK.to_string())
    }

    async fn let_go_for_another(&self) -> Result<(), String> {
        if self.has_jobs() {
            return Err(words::AT_WORK.to_string());
        }
        self.let_go().await;
        Ok(())
    }

    async fn hold(&self) -> Result<Held<'_>, String> {
        let chosen = self.chosen.read().await;
        if self.core.shown.folder().is_some() {
            return Ok(Held::Here(chosen));
        }
        drop(chosen);
        let chosen = self.chosen.write().await;
        if self.core.shown.folder().is_none() {
            let folder = chosen.as_deref().ok_or(words::NO_PROJECT)?;
            if !self.take(folder).await? {
                let folder = folder
                    .canonicalize()
                    .map_err(|_| words::no_folder(folder))?;
                return Ok(Held::Elsewhere(folder));
            }
        }
        Ok(Held::Here(RwLockWriteGuard::downgrade(chosen)))
    }

    /// False when another program has the project and keeps it.
    async fn take(&self, folder: &Path) -> Result<bool, String> {
        let at = ProjectAt {
            dir: folder.display().to_string(),
        };
        match ask::<ProjectOpen>(&self.client(), at).await {
            Ok(_) => {
                self.list_choice().await;
                Ok(true)
            }
            Err(refusal) if refusal.reason == Reason::OpenElsewhere.as_str() => Ok(false),
            Err(refusal) => Err(words::not_opened(folder, &refusal)),
        }
    }

    /// Only what an agent opens comes first in the user's list of projects: it is let go of and taken
    /// again many times while the agent works.
    async fn list_choice(&self) {
        if self.is_new_choice.swap(false, Ordering::Relaxed) {
            let listed = self.core.project.ask(|desk| {
                desk.list_open_first();
                Ok(())
            });
            listed.await.ok();
        }
    }

    fn client(&self) -> Arc<dyn Client> {
        Arc::new(LocalClient::new(Arc::clone(&self.core)))
    }

    /// `project_open`: another project, or a new one of a folder with footage.
    async fn open(&self, path: &Path, message: &Value) -> Result<Value, String> {
        let id = &message["id"];
        let folder = path.canonicalize().map_err(|_| words::no_folder(path))?;
        if let Some(fixed) = &self.fixed
            && !is_same_folder(fixed, &folder)
        {
            return Err(words::fixed(fixed));
        }
        let mut chosen = self.free_to_choose().await?;
        let open = self.core.shown.folder();
        let is_open = open.is_some_and(|open| is_same_folder(&open, &folder));
        if !is_open && self.core.shown.folder().is_some() {
            self.let_go_for_another().await?;
        }
        if !is_project(&folder) {
            *chosen = None;
            let answer = self.make_of_footage(message).await;
            chosen.clone_from(&self.core.shown.folder());
            self.follows_app.store(chosen.is_none(), Ordering::Relaxed);
            return Ok(answer);
        }
        self.is_new_choice.store(true, Ordering::Relaxed);
        self.follows_app.store(false, Ordering::Relaxed);
        let is_here = is_open || self.take(&folder).await?;
        if is_open {
            self.list_choice().await;
        }
        *chosen = Some(folder.clone());
        drop(chosen);
        let shown = folder.display();
        if is_here {
            let opened = format!("Project opened at {shown}.");
            return Ok(tool_answer(id, &opened, false));
        }
        if !self.app.has(&folder).await? {
            return Err(words::no_answer(&folder));
        }
        let opened = format!(
            "{shown} is open in Uncut, so your calls work on it there and the user sees your edits appear."
        );
        Ok(tool_answer(id, &opened, false))
    }

    async fn make_of_footage(&self, message: &Value) -> Value {
        let mut params = message["params"].clone();
        let arguments: Map<String, Value> = arguments_of(&mut params);
        let edits = self.core.clients.edits_of(&params);
        let made = project::open(&self.core, &arguments, &edits).await;
        let result = result_of(&made, &edits);
        serde_json::json!({ "jsonrpc": "2.0", "id": message["id"], "result": result })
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
