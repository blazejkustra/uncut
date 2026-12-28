//! The end of a turn: what it leaves tidied up, how it ended, and what comes after it.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use uncut_model::JsonField;
use uncut_protocol::agent::{Cleanup, ItemKind, StepStatus, TurnEdit, TurnItem, TurnStatus};
use uncut_store::session::{AgentEdit, Edit};
use uncut_store::{EditingSession, iso_now};

use super::Team;
use super::alarms::Alarm;
use crate::cleanup;
use crate::hosts::{TurnEnd, on_project};
use crate::message::nudge::{self, Finished};
use crate::notes::note_since;
use crate::session::writing::{is_uncuts, settle_items, short_name};

const FOLLOW_THE_PLAN: &str =
    "Change what no longer follows it, then finish. Say in your reply what you changed for it.";

/// A long translation comes in many parts, each an edit.
const TRANSLATES: &str = "captions_translate";

/// How a turn ended.
#[derive(Debug)]
pub(super) struct Ended {
    pub status: TurnStatus,
    pub error: Option<String>,
    /// None: from its start until now.
    pub seconds: Option<f64>,
}

impl Ended {
    pub fn with(status: TurnStatus) -> Self {
        Self {
            status,
            error: None,
            seconds: None,
        }
    }

    pub fn failed(why: String) -> Self {
        Self {
            error: Some(why),
            ..Self::with(TurnStatus::Error)
        }
    }
}

pub(super) fn now_ms() -> f64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    since.as_millis() as f64
}

/// With one decimal.
fn as_seconds(milliseconds: f64) -> f64 {
    uncut_compat::number::round(milliseconds / 100.0) / 10.0
}

/// The project after its empty tracks went, and what the agent has to be told of others.
struct Swept {
    edit: Option<TurnEdit>,
    tracks: Vec<String>,
    /// Those that undo and the history can bring back.
    states: Vec<Arc<Value>>,
}

impl Team {
    /// Ends the turn, tells everyone, and sends the message that waited for it.
    pub(super) fn finish(&mut self, agent: &str, ended: Ended) {
        if !self.settle_turn(agent, ended) {
            return;
        }
        self.look();
        self.save(agent);
        self.publish();
        self.send_queued(agent);
    }

    /// Ends the turn without saving it. False when none was running.
    pub(super) fn settle_turn(&mut self, agent: &str, ended: Ended) -> bool {
        self.drop_cards(agent);
        let revision = self.revision();
        let Some(member) = self.member_mut(agent) else {
            return false;
        };
        let aside = member.running_turn().and_then(|it| member.aside_from(it));
        let Some(running) = member.running.take() else {
            return false;
        };
        running.work.cancel();
        member.warning = None;
        if let Some(held) = member.held_mut(&running.turn) {
            held.bounds.end = revision;
        }
        let lasted = running.started.elapsed();
        member.change_turn(&running.turn, |turn| {
            turn.items.truncate(aside.unwrap_or(usize::MAX));
            turn.status = ended.status;
            turn.error = ended.error;
            turn.finished_at = Some(iso_now());
            turn.seconds = Some(
                ended
                    .seconds
                    .unwrap_or_else(|| as_seconds(lasted.as_millis() as f64)),
            );
            let steps = match ended.status {
                TurnStatus::Done => StepStatus::Done,
                _ => StepStatus::Error,
            };
            settle_items(turn, steps);
        });
        self.tell_end(agent, &running.turn, lasted);
        self.rest(running.session, &running.turn);
        true
    }

    fn tell_end(&self, agent: &str, turn: &str, lasted: Duration) {
        let turns = self.member(agent).map(|member| member.turns.as_slice());
        let mut turns = turns.unwrap_or_default().iter().map(|held| &held.turn);
        let turn = turns.find(|it| it.id == turn);
        if let (Some(tell), Some(turn)) = (&self.shared.hosts.turn_ended, turn) {
            let steps = turn.items.iter();
            tell(&TurnEnd {
                status: turn.status,
                error: turn.error.as_deref(),
                lasted,
                edits: turn.edits.len(),
                steps: steps.filter(|it| it.kind == ItemKind::Step).count(),
            });
        }
    }

    /// The session waits for the next message, for a while.
    fn rest(&mut self, id: crate::session::SessionId, turn: &str) {
        self.alarms.cancel(&Alarm::Interrupt(id));
        let session = self.sessions.get_mut(&id);
        let Some(session) = session.filter(|it| it.turn.as_deref() == Some(turn)) else {
            return;
        };
        session.turn = None;
        session.waiting = None;
        session.has_worked = true;
        if !session.is_closed {
            self.set_alarm(self.shared.times.idle, Alarm::Idle(id));
        }
    }

    fn revision(&self) -> Option<i64> {
        let loaded = self.loaded.as_ref()?;
        let shown = self.shared.hosts.desk.shown();
        let shown = shown.filter(|view| view.opening == loaded.view.opening);
        Some(shown.map_or(loaded.view.revision, |view| view.revision))
    }

    /// What a turn at its end still has to do: follow what the user changed in the plan, or ask the
    /// critic, once.
    pub(super) fn reminder(&mut self, agent: &str) -> Option<String> {
        if self.member(agent)?.running.as_ref()?.is_stopped {
            return None;
        }
        let changed = self.take_plan_news(agent);
        let more = changed
            .map(|changed| format!("{changed}\n{FOLLOW_THE_PLAN}"))
            .or_else(|| self.critic_reminder(agent))?;
        self.member_mut(agent)?.running.as_mut()?.has_gone_on = true;
        Some(more)
    }

    fn critic_reminder(&mut self, agent: &str) -> Option<String> {
        let plan = self.loaded.as_ref()?.plan.clone();
        let member = self.member_mut(agent)?;
        let turn = member.running_turn()?.clone();
        let running = member.running.as_mut()?;
        if running.is_reminded {
            return None;
        }
        let done = running.work_done;
        let is_translation = |edit: &&TurnEdit| {
            let item = edit.at.and_then(|at| turn.items.get(at));
            let tool = item.and_then(|item| item.tool.as_deref());
            tool.is_some_and(|tool| short_name(tool) == TRANSLATES)
        };
        let translations = turn.edits.iter().filter(is_translation).count();
        let reminder = nudge::reminder(&Finished {
            access: running.access,
            prompt: &turn.prompt,
            brief: plan.brief.as_ref(),
            has_storyboard: plan.storyboard.is_some(),
            was_reviewed_before: !plan.reviews.is_empty(),
            has_planned: done.has_planned,
            reviews: done.reviews,
            graphic_writes: done.graphic_writes,
            edits: turn.edits.len() - translations,
        });
        running.is_reminded = reminder.is_some();
        running.reminded_at = reminder.is_some().then_some(turn.items.len());
        reminder
    }

    /// Takes away what the turn left unused, then ends it well.
    pub(super) fn tidy_up(&mut self, agent: &str, milliseconds: Option<f64>) {
        let ended = Ended {
            seconds: milliseconds.map(as_seconds),
            ..Ended::with(TurnStatus::Done)
        };
        let Some(turn) = self.sweep(agent) else {
            return self.finish(agent, ended);
        };
        let Turned {
            id,
            folder,
            written,
            swept,
        } = turn;
        let agents = self.agents.clone();
        let agent = agent.to_string();
        self.shared.runtime.spawn(async move {
            let tracks = swept.tracks;
            let states = swept.states;
            let of_turn = id.clone();
            let moved = tokio::task::spawn_blocking(move || {
                let states: Vec<_> = states.iter().map(|state| state.to_string()).collect();
                let unused = cleanup::unused_graphics(&folder, &written, &states);
                cleanup::to_trash(&folder, &of_turn, unused)
            });
            let graphics = moved.await.ok().and_then(Result::ok).unwrap_or_default();
            let end = move |team: &mut Team| {
                team.note_cleanup(
                    &agent,
                    &id,
                    Cleanup {
                        graphics,
                        tracks,
                        restored: None,
                    },
                );
                let is_same = team
                    .member(&agent)
                    .and_then(|member| member.running.as_ref());
                if is_same.is_some_and(|running| running.turn == id) {
                    team.finish(&agent, ended);
                }
            };
            agents.tell(end).await;
        });
    }

    fn note_cleanup(&mut self, agent: &str, turn: &str, cleanup: Cleanup) {
        if cleanup.graphics.is_empty() && cleanup.tracks.is_empty() {
            return;
        }
        if let Some(member) = self.member_mut(agent) {
            member.change_turn(turn, |turn| turn.cleanup = Some(cleanup));
        }
    }

    /// Takes no more calls, removes the empty tracks and finds which graphics may go. None when
    /// there is nothing to look for.
    fn sweep(&mut self, agent: &str) -> Option<Turned> {
        let folder = self.folder()?;
        let opening = self.loaded.as_ref()?.view.opening;
        let reader = self.reader(agent);
        let member = self.member_mut(agent)?;
        let written = own_graphics(member);
        let seen_to = member.seen_to;
        let running = member.running.as_mut()?;
        running.is_ending = true;
        if running.is_stopped || (running.added_tracks.is_empty() && written.is_empty()) {
            return None;
        }
        let id = running.turn.clone();
        let (turn, added) = (id.clone(), running.added_tracks.clone());
        let has_graphics = !written.is_empty();
        let desk = &*self.shared.hosts.desk;
        let (swept, is_news) = on_project(desk, opening, move |session| {
            let swept = sweep(session, &turn, &added, has_graphics);
            let is_news = !note_since(session, seen_to, &reader).text.is_empty();
            (swept, is_news)
        })?;
        if let Some(edit) = &swept.edit {
            let revision = edit.revision;
            self.note_edit(agent, edit.clone());
            if let Some(member) = self.member_mut(agent).filter(|_| !is_news) {
                member.given.insert(revision);
            }
        }
        Some(Turned {
            id,
            folder,
            written,
            swept,
        })
    }

    /// An edit the running turn made, beside the step that made it.
    pub(super) fn note_edit(&mut self, agent: &str, edit: TurnEdit) {
        if let Some(member) = self.member_mut(agent) {
            member.change_running(|_, turn| {
                let last = turn.items.iter().rposition(is_uncuts_step);
                turn.edits.push(TurnEdit {
                    at: edit.at.or(last),
                    ..edit
                });
            });
        }
        self.look();
    }
}

fn is_uncuts_step(item: &TurnItem) -> bool {
    item.is_running() && item.tool.as_deref().is_some_and(is_uncuts)
}

struct Turned {
    id: String,
    folder: PathBuf,
    /// The graphics that this agent wrote, now or before.
    written: Vec<String>,
    swept: Swept,
}

/// Those the user put back stay.
fn own_graphics(member: &super::Member) -> Vec<String> {
    let turns = || member.turns.iter().map(|held| &held.turn);
    let cleanups = turns().filter_map(|turn| turn.cleanup.as_ref());
    let restored = cleanups.filter(|cleanup| cleanup.restored == Some(true));
    let restored: BTreeSet<_> = restored.flat_map(|cleanup| &cleanup.graphics).collect();
    let written = turns().flat_map(|turn| turn.graphics.iter().flatten());
    let written: BTreeSet<_> = written.filter(|name| !restored.contains(name)).collect();
    written.into_iter().cloned().collect()
}

fn sweep(
    session: &mut EditingSession,
    turn: &str,
    added: &BTreeSet<String>,
    has_graphics: bool,
) -> Swept {
    let empty = cleanup::empty_tracks(session.project(), added);
    let edit = remove_tracks(session, turn, &empty);
    let tracks = if edit.is_some() { empty } else { Vec::new() };
    let states = if has_graphics {
        states_in_use(session)
    } else {
        Vec::new()
    };
    Swept {
        edit,
        tracks,
        states,
    }
}

fn remove_tracks(session: &mut EditingSession, turn: &str, tracks: &[String]) -> Option<TurnEdit> {
    if tracks.is_empty() {
        return None;
    }
    let ops = tracks
        .iter()
        .map(|track| json!({ "op": "delete_track", "track": track }));
    let summary = match tracks.len() {
        1 => "Removed an empty track".to_string(),
        count => format!("Removed {count} empty tracks"),
    };
    let edit = Edit {
        base_revision: Some(session.revision()),
        summary: Some(summary.clone()),
        agent: Some(AgentEdit::new(turn)),
        ..Edit::new(Value::Array(ops.collect()))
    };
    let snapshot = session.edit(&edit).ok()?;
    let lines = tracks
        .iter()
        .map(|track| format!("Removed the empty track {track}"));
    Some(TurnEdit {
        revision: snapshot.revision,
        summary,
        lines: lines.collect(),
        at: None,
        media: None,
    })
}

fn states_in_use(session: &mut EditingSession) -> Vec<Arc<Value>> {
    let mut states = vec![Arc::new(session.project().to_value())];
    let newest = session.revision();
    let oldest = (newest - cleanup::REVISIONS_IN_USE).max(0);
    let history = session.storage_mut().history_mut();
    states.extend((oldest..newest).filter_map(|revision| history.state_at(revision).ok()));
    states
}
