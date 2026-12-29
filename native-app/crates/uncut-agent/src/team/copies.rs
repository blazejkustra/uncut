//! Copies of the open project that a chat made. Its tools work on one of them when the call names
//! it, and on the open project otherwise.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::text::trim;
use uncut_protocol::agent::{Turn, TurnCopy, TurnEdit};

use super::Team;
use super::member::Member;
use super::tools::ToolCaller;
use crate::hosts::{MediaDesk, ProjectView};
use crate::permissions::{RealDisk, real};
use crate::tools::{self, Arguments, changes_project, takes_project};

const ARGUMENT: &str = "project";
/// Names the open project.
const OPEN: &str = "open";
const NOT_MADE_NOW: &str = "Not removed: only a copy that you made in this turn can go. Tell the user about it instead; they decide what happens to their projects.";

#[derive(Clone, Debug)]
pub struct CopyInWork {
    pub opening: u64,
    pub folder: PathBuf,
    pub name: String,
}

/// The name that a copy's folder has.
fn name_of(folder: &Path) -> String {
    let name = folder.file_stem().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

impl Member {
    /// The newest revision it has read, and those it was given.
    pub fn known(&mut self, copy: Option<&CopyInWork>) -> (&mut i64, &mut HashSet<i64>) {
        match copy {
            Some(copy) => {
                let known = self.copies.entry(copy.folder.clone()).or_default();
                (&mut known.seen_to, &mut known.given)
            }
            None => (&mut self.seen_to, &mut self.given),
        }
    }

    /// Those that lie beside this project, each once, the newest first.
    fn copies_beside(&self, project: &Path) -> Vec<&TurnCopy> {
        let mut found: Vec<&TurnCopy> = Vec::new();
        let turns = self.turns.iter().rev().map(|held| &held.turn);
        for copy in turns.flat_map(|turn| turn.copies.iter().rev()) {
            let is_known = found.iter().any(|known| known.dir == copy.dir);
            if !is_known && Path::new(&copy.dir).parent() == project.parent() {
                found.push(copy);
            }
        }
        found
    }

    fn copies_of_this_turn(&self) -> impl Iterator<Item = &TurnCopy> {
        let turn = self.running_turn().into_iter();
        let copies = turn.flat_map(|turn| &turn.copies);
        copies.filter(|copy| copy.is_new)
    }
}

impl ToolCaller {
    pub fn copy(&self) -> Option<&CopyInWork> {
        self.copy.as_ref()
    }

    /// The part of a film that something is counted for.
    pub(super) fn part_here(&self, part: String) -> String {
        match &self.copy {
            Some(copy) => format!("{}\n{part}", copy.name),
            None => part,
        }
    }

    /// The copy that a call names. Without a name in a turn that made a copy, a change could mean
    /// either, so it has to say which.
    pub(super) async fn take_copy(
        &self,
        tool: &str,
        arguments: &mut Arguments,
    ) -> Result<Option<CopyInWork>, String> {
        if !takes_project(tool) {
            return match arguments.contains_key(ARGUMENT) && !tools::has_own_project(tool) {
                true => Err(format!("{tool} works on the open project alone.")),
                false => Ok(None),
            };
        }
        let named = match arguments.shift_remove(ARGUMENT) {
            None | Some(Value::Null) => None,
            Some(Value::String(name)) => Some(trim(&name).to_string()),
            Some(_) => return Err("project must be the name of a copy.".to_string()),
        };
        let changes = changes_project(tool, arguments);
        let found = self.with_turn(move |team, agent| match named {
            Some(name) => team.copy_named(agent, &name),
            None if changes => team.refuse_unnamed(agent).map(|()| None),
            None => Ok(None),
        });
        found.await.unwrap_or(Ok(None))
    }

    /// The turn made this copy.
    pub(crate) async fn made_copy(&self, folder: PathBuf) {
        self.with_turn(move |team, agent| {
            let made = TurnCopy {
                dir: folder.display().to_string(),
                name: name_of(&folder),
                is_new: true,
                edits: Vec::new(),
            };
            if let Some(member) = team.member_mut(agent) {
                member.change_running(|_, turn| turn.copies.push(made));
            }
            team.save(agent);
            team.publish();
        })
        .await;
    }

    /// The same caller, for the copy in this folder.
    pub(crate) async fn on_copy(&self, folder: PathBuf) -> Option<Self> {
        let place = folder.clone();
        let look = move |team: &mut Team, _: &str| team.shared.hosts.desk.beside(&place);
        let view = self.with_turn(look).await?.ok()?;
        let mut caller = self.clone();
        caller.copy = Some(CopyInWork {
            opening: view.opening,
            name: name_of(&folder),
            folder,
        });
        Some(caller)
    }

    /// Deletes the copy that the call is about.
    pub(crate) async fn remove_copy(&self) -> Result<String, String> {
        let Some(copy) = self.copy.clone() else {
            return Err(NOT_MADE_NOW.to_string());
        };
        let removed = self.with_turn(move |team, agent| team.remove_copy(agent, &copy));
        let stopped = || Err("The turn was stopped.".to_string());
        removed.await.unwrap_or_else(stopped)
    }
}

impl Team {
    /// Whether a file, by its path without links, is media of the open project or of a copy that the
    /// chat made, and really is a picture, a video or a sound.
    pub(super) fn is_film_media(&self, agent: &str, path: &str, home: &str) -> bool {
        let (Some(loaded), Some(member)) = (&self.loaded, self.member(agent)) else {
            return false;
        };
        let hosts = &self.shared.hosts;
        let has = |view: &ProjectView| {
            let folder = view.folder.display().to_string();
            let mut media = view.project.media.iter();
            media.any(|media| real(&media.path, &folder, home, &RealDisk) == path)
        };
        let is_in_copy = || {
            let mut copies = member.copies_beside(&loaded.view.folder).into_iter();
            copies.any(|copy| {
                let seen = hosts.desk.beside(Path::new(&copy.dir));
                seen.is_ok_and(|view| has(&view))
            })
        };
        let is_media = |host: &Arc<dyn MediaDesk>| host.is_media(Path::new(path));
        (has(&loaded.view) || is_in_copy()) && hosts.media.as_ref().is_some_and(is_media)
    }

    fn copy_named(&self, agent: &str, name: &str) -> Result<Option<CopyInWork>, String> {
        let (Some(loaded), Some(member)) = (&self.loaded, self.member(agent)) else {
            return Ok(None);
        };
        let open = &loaded.view;
        let is_it = |dir: &Path| {
            let same = |known: &str| known.to_lowercase() == name.to_lowercase();
            same(&name_of(dir)) || same(&dir.to_string_lossy())
        };
        if name == OPEN || is_it(&open.folder) {
            return Ok(None);
        }
        let copies = member.copies_beside(&open.folder);
        let Some(copy) = copies.iter().find(|copy| is_it(Path::new(&copy.dir))) else {
            return Err(unknown(name, &copies));
        };
        let folder = PathBuf::from(&copy.dir);
        let seen = self.shared.hosts.desk.beside(&folder);
        let seen = seen.map_err(|why| format!("{} can't be opened now. {why}", copy.name))?;
        Ok(Some(CopyInWork {
            opening: seen.opening,
            name: name_of(&folder),
            folder,
        }))
    }

    fn refuse_unnamed(&self, agent: &str) -> Result<(), String> {
        let made = self.member(agent).map(Member::copies_of_this_turn);
        let Some(copy) = made.into_iter().flatten().last() else {
            return Ok(());
        };
        let name = &copy.name;
        Err(format!(
            "Not done: you made the copy \"{name}\" in this turn, so say which film this changes. project: \"{name}\" is the copy. project: \"{OPEN}\" is the user's open film: only when they asked for a change of that film itself, never to shape the copy."
        ))
    }

    /// The copy's history has the edit, and the turn tells of it.
    pub(super) fn note_copy_edit(
        &mut self,
        agent: &str,
        turn: &str,
        copy: &CopyInWork,
        edit: TurnEdit,
    ) {
        let edit = TurnEdit { at: None, ..edit };
        if let Some(member) = self.member_mut(agent) {
            member.change_turn(turn, |turn| edits_of(turn, copy).push(edit));
        }
    }

    fn remove_copy(&mut self, agent: &str, copy: &CopyInWork) -> Result<String, String> {
        let dir = copy.folder.display().to_string();
        let member = self.member(agent);
        let is_made_now = |member: &Member| member.copies_of_this_turn().any(|it| it.dir == dir);
        let Some(turn) = member
            .filter(|it| is_made_now(it))
            .and_then(Member::running_turn)
        else {
            return Err(NOT_MADE_NOW.to_string());
        };
        let turn = turn.id.clone();
        self.shared.hosts.desk.remove(&copy.folder, &turn)?;
        if let Some(member) = self.member_mut(agent) {
            member.copies.remove(&copy.folder);
            member.change_turn(&turn, |turn| turn.copies.retain(|it| it.dir != dir));
        }
        self.save(agent);
        self.publish();
        Ok(copy.name.clone())
    }
}

fn edits_of<'a>(turn: &'a mut Turn, copy: &CopyInWork) -> &'a mut Vec<TurnEdit> {
    let dir = copy.folder.display().to_string();
    let known = turn.copies.iter().position(|known| known.dir == dir);
    let place = known.unwrap_or_else(|| {
        turn.copies.push(TurnCopy {
            dir,
            name: copy.name.clone(),
            is_new: false,
            edits: Vec::new(),
        });
        turn.copies.len() - 1
    });
    &mut turn.copies[place].edits
}

fn unknown(name: &str, copies: &[&TurnCopy]) -> String {
    let names: Vec<_> = copies
        .iter()
        .map(|copy| format!("\"{}\"", copy.name))
        .collect();
    let known = match names.is_empty() {
        true => {
            "This chat has made none yet: format_change with where \"copy\" makes one.".to_string()
        }
        false => format!("This chat has made {}.", names.join(", ")),
    };
    format!(
        "There's no copy \"{name}\" that you may work on. {known} Leave project out for the open project."
    )
}
