//! What the tools of one turn may spend, download and export.

use uncut_compat::number::round;

use super::Team;
use super::copies::CopyInWork;
use super::member::Running;
use super::tools::ToolCaller;
use crate::hosts::on_project;
use crate::permissions::{RealDisk, named_folders};

pub const EXPORTS_OF_A_PART: usize = 3;
pub const EXPORTS: usize = 10;
pub const DOWNLOADS: usize = 20;
const DOWNLOADED_BYTES: u64 = 1024 * 1024 * 1024;
/// In dollars.
pub const MOST_SPENT: f64 = 10.0;

impl ToolCaller {
    pub(super) async fn with_running<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Running) -> T + Send + 'static,
    ) -> Option<T> {
        let done = self.with_turn(move |team, agent| {
            let running = team.member_mut(agent)?.running.as_mut()?;
            Some(work(running))
        });
        done.await.flatten()
    }

    /// Counts a download and gives the bytes it may have. Refused past the limits of a turn.
    pub async fn take_download(&self) -> Result<u64, String> {
        let taken = self.with_running(|running| {
            let used = &mut running.used;
            if used.downloads >= DOWNLOADS {
                return Err(format!(
                    "Not downloaded: {DOWNLOADS} downloads is the most for one turn."
                ));
            }
            let left = DOWNLOADED_BYTES.saturating_sub(used.downloaded_bytes);
            if left == 0 {
                return Err("Not downloaded: this turn already downloaded 1 GB.".to_string());
            }
            used.downloads += 1;
            Ok(left)
        });
        let stopped = || Err("The turn was stopped.".to_string());
        taken.await.unwrap_or_else(stopped)
    }

    pub async fn add_downloaded(&self, bytes: u64) {
        self.with_running(move |running| running.used.downloaded_bytes += bytes)
            .await;
    }

    /// The exports this turn started of a part of the timeline, and all of them.
    pub async fn exports_of(&self, part: String) -> (usize, usize) {
        let part = self.part_here(part);
        let counted = self.with_running(move |running| {
            let exports = &running.used.exports;
            let of_part = exports.get(&part).copied().unwrap_or_default();
            (of_part, exports.values().sum())
        });
        counted.await.unwrap_or_default()
    }

    pub async fn count_export(&self, part: String) {
        let part = self.part_here(part);
        self.with_running(move |running| {
            *running.used.exports.entry(part).or_default() += 1;
        })
        .await;
    }

    /// Whether this chat has read something of the web.
    pub async fn is_web_used(&self) -> bool {
        let used = self.with_turn(|team, agent| {
            let member = team.member(agent);
            member.is_none_or(|member| member.rights.is_web_used)
        });
        used.await.unwrap_or(true)
    }

    /// What the user wrote for this turn.
    pub async fn prompt(&self) -> String {
        self.said().await.pop().unwrap_or_default()
    }

    /// What the user wrote in this chat since it was opened, the newest last.
    pub async fn said(&self) -> Vec<String> {
        let said = self.with_turn(|team, agent| Some(team.member(agent)?.rights.said.clone()));
        said.await.flatten().unwrap_or_default()
    }

    /// What the user typed into the cards of questions since the chat was opened.
    pub async fn answers(&self) -> Vec<String> {
        let answers =
            self.with_turn(|team, agent| Some(team.member(agent)?.rights.answers.clone()));
        answers.await.flatten().unwrap_or_default()
    }

    /// Folders the user types into a card count as those in a message do. The answer is kept as
    /// "to Desktop", for whoever looks for a place in it.
    pub async fn note_answer(&self, answer: &str) {
        let (answer, home) = (format!("to {answer}"), self.home());
        self.with_turn(move |team, agent| {
            let folder = team.folder().unwrap_or_default();
            let named = named_folders(&answer, &folder.to_string_lossy(), &home, &RealDisk);
            team.take_named_folders(agent, &named);
            if let Some(member) = team.member_mut(agent) {
                member.rights.answers.push(answer);
            }
        })
        .await;
    }

    /// In dollars.
    pub async fn spent(&self) -> f64 {
        let spent = self.with_turn(|team, agent| {
            let member = team.member(agent)?;
            let before = member.running.as_ref()?.spent_before;
            Some(before + member.running_turn()?.spend.unwrap_or_default())
        });
        spent.await.flatten().unwrap_or_default()
    }

    /// Books an estimate before anything is sent, unless it goes past what a turn may spend.
    pub async fn reserve(&self, estimate: f64) -> bool {
        let reserved = self.with_turn(move |team, agent| {
            let is_reserved = team.member_mut(agent)?.change_running(|running, turn| {
                let spent = turn.spend.unwrap_or_default();
                if estimate > 0.0 && running.spent_before + spent + estimate > MOST_SPENT {
                    return false;
                }
                turn.spend = shown(spent + estimate);
                true
            });
            team.publish();
            is_reserved
        });
        reserved.await.flatten().unwrap_or_default()
    }

    /// Puts what it cost in the place of the estimate, also when the turn was stopped meanwhile.
    pub async fn settle(&self, estimate: f64, cost: f64) {
        self.with_any_turn(move |team, agent, turn| {
            if let Some(member) = team.member_mut(agent) {
                member.change_turn(turn, |turn| {
                    let spent = turn.spend.unwrap_or_default();
                    turn.spend = shown((spent - estimate).max(0.0) + cost);
                });
            }
            team.save(agent);
            team.publish();
        })
        .await;
    }

    /// Graphics this turn wrote, which are cleaned up when nothing uses them.
    pub async fn wrote_graphic(&self, name: String) {
        let is_open_project = self.copy.is_none();
        self.with_turn(move |team, agent| {
            if let Some(member) = team.member_mut(agent) {
                member.change_running(|running, turn| {
                    running.work_done.graphic_writes += 1;
                    if !is_open_project {
                        return;
                    }
                    let graphics = turn.graphics.get_or_insert_default();
                    graphics.retain(|other| *other != name);
                    graphics.push(name);
                    let past = graphics.len().saturating_sub(MOST_GRAPHICS);
                    graphics.drain(..past);
                });
            }
            team.save(agent);
        })
        .await;
    }
}

const MOST_GRAPHICS: usize = 200;

/// To a tenth of a cent. None when it is nothing.
fn shown(dollars: f64) -> Option<f64> {
    Some(round(dollars * 1000.0) / 1000.0).filter(|dollars| *dollars > 0.0)
}

impl Team {
    /// Tells what others changed since the agent last read the project.
    pub(super) fn others(
        &mut self,
        agent: &str,
        copy: Option<&CopyInWork>,
    ) -> Option<crate::tools::Others> {
        let opening = self.opening(copy)?;
        let editor = self.editor(agent, copy)?;
        let desk = &*self.shared.hosts.desk;
        on_project(desk, opening, move |session| editor.others(session))
    }
}
