//! Uncut's tools for the turns that run. A call belongs to the session whose token it brings, and
//! counts only while that session works on a turn.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use uncut_compat::text::utf16_len;
use uncut_protocol::agent::{
    AgentUi, Approval, CardReply, EditAsk, ExportSpans, ItemCard, ItemKind, Turn, TurnItem,
};

use super::asks::{Asks, Cards};
use super::cards::{Card, CardAnswer, Patience, Purpose, Verdict, new_card};
use super::client_edits::OfClient;
use super::copies::CopyInWork;
use super::outside::OUTSIDE;
use super::plans::PlanChanges;
use super::{Agents, Team};
use crate::hosts::{Hosts, ProjectView, on_project};
use crate::js::head;
use crate::message::brand::Brand;
use crate::message::names::{Names, friendly};
use crate::permissions::Access;
use crate::plan::request_of;
use crate::process::GroupId;
use crate::session::{SessionId, writing::short_name};
use crate::tools::{
    self, Arguments, Call, Edited, Editor, Gate, Making, Shown, ToolAnswer, ToolPart,
};

const ENDED: &str = "Uncut refused the call: this agent turn has ended.";
const STOPPED: &str = "The turn was stopped.";
const CLOSED: &str = "The project was closed.";
const COPY_CLOSED: &str = "The copy can't be worked on now: it was moved, deleted, or is open in another Uncut. Tell the user.";

/// The running turn that calls a tool.
#[derive(Clone)]
pub struct ToolCaller {
    pub(super) agents: Agents,
    agent: String,
    turn: String,
    access: Access,
    ranges: ExportSpans,
    work: CancellationToken,
    /// What the agent had been told when it made the call.
    pub(super) known_changes: PlanChanges,
    /// The copy that the call is about, in place of the open project.
    pub(super) copy: Option<CopyInWork>,
    chat_folder: PathBuf,
    is_outside: bool,
    pub(super) of_client: Option<OfClient>,
}

impl Agents {
    pub(crate) fn version(&self) -> &str {
        self.shared.options.environment.version()
    }

    /// The programs of the session with this token.
    pub(crate) async fn group_of(&self, token: String) -> Option<GroupId> {
        let group = self.wait_for(move |team| {
            let id = team.session_of(&token)?;
            team.sessions
                .get(&id)
                .map(|session| session.program.group())
        });
        group.await.flatten()
    }

    /// Those of the plugins that run too.
    pub(super) async fn offered_tools(&self) -> Vec<Value> {
        let of_plugins = match &self.shared.hosts.workshop {
            Some(workshop) => workshop.plugin_tools().await.unwrap_or_default(),
            None => Vec::new(),
        };
        let mut listed = tools::listed_beside(&of_plugins);
        listed.extend(of_plugins);
        listed
    }

    /// What an agent's program may call. None when no session has this token.
    pub(crate) async fn tools_of(&self, token: String) -> Option<Vec<Value>> {
        let listed = self.offered_tools().await;
        let length = utf16_len(&uncut_compat::json::stringify(&Value::Array(
            listed.clone(),
        )));
        let is_known = self.wait_for(move |team| {
            let session = team
                .session_of(&token)
                .and_then(|id| team.sessions.get_mut(&id));
            session
                .map(|session| session.tools_length = length)
                .is_some()
        });
        is_known.await.filter(|is_known| *is_known).map(|_| listed)
    }

    /// Runs a tool for the turn that the session of this token works on.
    pub(crate) async fn call(&self, token: String, name: &str, arguments: Arguments) -> ToolAnswer {
        let caller = self
            .wait_for(move |team| team.caller(&token))
            .await
            .flatten();
        let Some(caller) = caller else {
            return ToolAnswer::refused(ENDED);
        };
        let name = short_name(name).to_string();
        if self.shared.options.environment.logs_calls() {
            caller.log_unannounced(&name, &arguments).await;
        }
        caller.work_on(&name, arguments).await
    }
}

impl ToolCaller {
    pub fn hosts(&self) -> &Hosts {
        &self.agents.shared.hosts
    }

    pub fn access(&self) -> Access {
        self.access
    }

    pub fn agent(&self) -> &str {
        &self.agent
    }

    pub fn turn(&self) -> &str {
        &self.turn
    }

    /// For one call of an outside agent. Its work ends with the turn's, or alone.
    pub(super) fn of_client(self, client: OfClient) -> Self {
        Self {
            work: self.work.child_token(),
            of_client: Some(client),
            ..self
        }
    }

    /// The open project has a new revision, which the call made.
    pub(crate) fn made(&self, revision: i64) {
        if let Some(client) = self.of_client.as_ref().filter(|_| self.copy.is_none()) {
            client.add(revision);
        }
    }

    /// The call came from an agent that isn't Uncut's.
    pub fn is_outside(&self) -> bool {
        self.is_outside
    }

    pub fn home(&self) -> String {
        let home = self.agents.shared.options.environment.home();
        home.to_string_lossy().into_owned()
    }

    /// Uncut's own data.
    pub fn data_folder(&self) -> &Path {
        &self.agents.shared.options.data_folder
    }

    /// The project that has the chat, and with it the pictures that the chat shows.
    pub fn chat_folder(&self) -> &Path {
        &self.chat_folder
    }

    /// None: until the export is over.
    pub fn export_wait(&self) -> Option<Duration> {
        let longest = self.agents.shared.times.export;
        (!self.is_outside).then_some(longest)
    }

    /// What an export may be limited to.
    pub fn ranges(&self) -> ExportSpans {
        self.ranges
    }

    /// Ends when the user stops the turn.
    pub fn work(&self) -> &CancellationToken {
        &self.work
    }

    /// A call that the agent's own stream hasn't shown runs all the same.
    async fn log_unannounced(&self, name: &str, arguments: &Arguments) {
        let call = (name.to_owned(), Value::Object(arguments.clone()));
        let is_announced = self.with_running(move |running| {
            let place = running.announced.iter().position(|known| *known == call);
            place
                .map(|place| running.announced.swap_remove(place))
                .is_some()
        });
        if is_announced.await == Some(false) {
            let turn = &self.turn;
            eprintln!(
                "[uncut] agent call {name} wasn't announced in the stream of turn {turn} (run anyway)"
            );
        }
    }

    /// Until the turn is stopped.
    pub(super) async fn work_on(self, name: &str, arguments: Arguments) -> ToolAnswer {
        let work = self.work.clone();
        let answer = tokio::select! {
            biased;
            () = work.cancelled() => return ToolAnswer::refused(STOPPED),
            answer = self.clone().run(name, arguments) => answer,
        };
        self.with_note(answer).await
    }

    async fn run(mut self, name: &str, mut arguments: Arguments) -> ToolAnswer {
        self.copy = match self.take_copy(name, &mut arguments).await {
            Ok(copy) => copy,
            Err(why) => return ToolAnswer::refused(why),
        };
        let Some(view) = self.view().await else {
            return ToolAnswer::refused(self.closed());
        };
        match tools::gate(self.access, name, &arguments, &view.project) {
            Gate::Open => {}
            Gate::Refused(why) => return ToolAnswer::refused(why),
            Gate::Asks(mut change) => {
                if let Some(copy) = &self.copy {
                    change.text = format!("{} in {}", change.text, copy.name);
                }
                let names = Names::of(&view.project);
                let lines = change.lines.iter().map(|line| friendly(Some(&names), line));
                let edit = EditAsk {
                    lines: lines.collect(),
                };
                let asked = self.ask(Asks::Edit, &change.text, Patience::Approval, |card| {
                    card.edit = Some(edit)
                });
                let refusal = match asked.await {
                    Ok(answer) => why_not(answer.verdict, &change.text),
                    Err(why) => Some(why),
                };
                if let Some(refusal) = refusal {
                    return ToolAnswer::refused(refusal);
                }
            }
        }
        // The user may have edited while the card waited.
        let Some(view) = self.view().await else {
            return ToolAnswer::refused(self.closed());
        };
        tools::run(
            name,
            Call {
                arguments,
                view,
                caller: self,
            },
        )
        .await
    }

    /// Works for the turn, unless it ended or was stopped.
    pub(super) async fn with_turn<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Team, &str) -> T + Send + 'static,
    ) -> Option<T> {
        let (agent, turn) = (self.agent.clone(), self.turn.clone());
        let done = self
            .agents
            .wait_for(move |team| team.is_open_to(&agent, &turn).then(|| work(team, &agent)));
        done.await.flatten()
    }

    fn closed(&self) -> &'static str {
        match self.copy {
            Some(_) => COPY_CLOSED,
            None => CLOSED,
        }
    }

    /// The project that the call is about.
    pub async fn view(&self) -> Option<ProjectView> {
        if let Some(copy) = self.copy.clone() {
            let look = move |team: &mut Team, _: &str| team.shared.hosts.desk.beside(&copy.folder);
            return self.with_turn(look).await?.ok();
        }
        let view = self.with_turn(|team, _| {
            team.look();
            team.loaded.as_ref().map(|loaded| loaded.view.clone())
        });
        view.await.flatten()
    }

    /// Asks the user on a card and waits for them. `fill` puts what the card is about on it.
    /// Refused when there is no window to ask in and they didn't allow it beforehand.
    pub async fn ask(
        &self,
        asks: Asks,
        text: &str,
        patience: Patience,
        fill: impl FnOnce(&mut Approval) + Send + 'static,
    ) -> Result<CardAnswer, String> {
        if let Some(decided) = self.cards().decide(asks, text) {
            return decided.map(|()| CardAnswer::new(Verdict::Allowed, CardReply::default()));
        }
        Ok(self.show_card(text, patience, fill).await)
    }

    pub fn has_window(&self) -> bool {
        matches!(self.cards(), Cards::InWindow)
    }

    fn cards(&self) -> &Cards {
        &self.agents.shared.options.cards
    }

    async fn show_card(
        &self,
        text: &str,
        patience: Patience,
        fill: impl FnOnce(&mut Approval) + Send + 'static,
    ) -> CardAnswer {
        let (tell, answer) = oneshot::channel();
        let mut shown = new_card(&self.turn, text);
        fill(&mut shown);
        let _waiting = Waiting {
            agents: self.agents.clone(),
            card: shown.id.clone(),
        };
        let show = move |team: &mut Team, agent: &str| {
            let times = team.shared.times;
            let wait = match patience {
                Patience::Approval => Some(times.approval),
                Patience::Question => Some(times.question),
                Patience::Permission => times.permission,
            };
            let purpose = Purpose::Tool(tell);
            team.show(
                agent,
                Card {
                    shown,
                    wait,
                    purpose,
                },
            );
        };
        let stopped = CardAnswer::new(Verdict::Stopped, CardReply::default());
        match self.with_turn(show).await {
            Some(()) => answer.await.unwrap_or(stopped),
            None => stopped,
        }
    }

    /// Whether the user allowed it in this chat before.
    pub async fn is_granted(&self, grant: &str) -> bool {
        let grant = grant.to_owned();
        let known = self.with_turn(move |team, agent| {
            let member = team.member(agent)?;
            Some(member.rights.grants.contains(&grant))
        });
        known.await.flatten() == Some(true)
    }

    pub async fn grant(&self, grant: String) {
        self.with_turn(move |team, agent| {
            if let Some(member) = team.member_mut(agent) {
                member.rights.grants.insert(grant);
            }
        })
        .await;
    }

    /// The agent was shown the project at a revision.
    pub async fn saw(&self, revision: i64) {
        let copy = self.copy.clone();
        self.with_turn(move |team, agent| {
            let known = team
                .member_mut(agent)
                .map(|member| member.known(copy.as_ref()));
            if let Some((seen_to, given)) = known {
                *seen_to = revision.max(*seen_to);
                given.insert(revision);
            }
            team.renew_notes();
        })
        .await;
    }

    pub async fn show(&self, shown: Shown, revision: i64) {
        self.with_turn(move |team, agent| {
            let members = team.loaded.iter_mut().flat_map(|it| &mut it.members);
            members.for_each(|member| member.ui = None);
            if let Some(member) = team.member_mut(agent)
                && let Some(running) = &mut member.running
            {
                running.shown_uis += 1;
                member.ui = Some(AgentUi {
                    id: format!("{}-{}", running.turn, running.shown_uis),
                    revision,
                    frame: shown.frame,
                    select: shown.select,
                    panel: shown.panel,
                });
            }
            team.publish();
        })
        .await;
    }

    /// Puts a card into the chat, before what the agent still does.
    pub async fn add_card(&self, card: ItemCard, text: String) {
        self.with_turn(move |team, agent| {
            if let Some(member) = team.member_mut(agent) {
                member.change_running(|_, turn| {
                    turn.items.push(TurnItem {
                        card: Some(Box::new(card)),
                        ..TurnItem::text(ItemKind::Card, head(&text, 300))
                    });
                });
            }
            team.save(agent);
            team.publish();
        })
        .await;
    }

    /// The kits and skills, as they are now.
    pub async fn brand(&self) -> Brand {
        self.agents.shared.brand().await
    }

    /// What the user asked for in the chat.
    pub async fn request(&self) -> String {
        let turns = self.with_turn(|team, agent| {
            let member = team.member(agent)?;
            let turns = member.turns.iter().map(|held| Arc::clone(&held.turn));
            Some(turns.collect::<Vec<_>>())
        });
        self.request_in(&turns.await.flatten().unwrap_or_default())
    }

    /// The longest message of the chat, and the one of this turn.
    pub fn request_in(&self, turns: &[Arc<Turn>]) -> String {
        let now = turns.iter().find(|turn| turn.id == self.turn);
        let said = turns.iter().map(|turn| turn.prompt.as_str());
        request_of(said, now.map_or("", |turn| &turn.prompt))
    }

    /// How many storyboards the turn has shown.
    pub async fn storyboards(&self) -> usize {
        let counted = self.with_turn(|team, agent| {
            let turn = team.member(agent)?.running_turn()?;
            let cards = turn.items.iter().filter_map(|item| item.card.as_ref());
            Some(cards.filter(|card| card.storyboard.is_some()).count())
        });
        counted.await.flatten().unwrap_or_default()
    }

    /// Makes an edit of the turn. A turn that was stopped makes none any more.
    pub(crate) async fn edit(&self, making: Making) -> ToolAnswer {
        let copy = self.copy.clone();
        let making = self.noted(making);
        let edited = self.with_turn(move |team, agent| team.edit(agent, copy.as_ref(), making));
        match edited.await {
            Some(Some(edited)) => edited.answer,
            Some(None) => ToolAnswer::refused(self.closed()),
            None => ToolAnswer::refused(STOPPED),
        }
    }

    /// Its client knows the edit as its own even when it doesn't wait for the answer.
    fn noted(&self, making: Making) -> Making {
        let Some(client) = self.of_client.clone().filter(|_| self.copy.is_none()) else {
            return making;
        };
        Box::new(move |session, editor| {
            let before = session.revision();
            let edited = making(session, editor);
            if session.revision() != before {
                client.add(session.revision());
            }
            edited
        })
    }

    /// The agent's next answer from Uncut says which calls failed because of their short names, and
    /// what the user changed in the plan meanwhile.
    async fn with_note(&self, mut answer: ToolAnswer) -> ToolAnswer {
        let bare = self.with_turn(|team, agent| {
            let running = team
                .member_mut(agent)
                .and_then(|member| member.running.as_mut());
            let bare = running.map(|running| std::mem::take(&mut running.bare_calls));
            team.publish();
            (bare.unwrap_or_default(), team.take_plan_news(agent))
        });
        let (bare, changed) = bare.await.unwrap_or_default();
        if !bare.is_empty() {
            answer.parts.push(ToolPart::Text(short_names_failed(&bare)));
        }
        answer.parts.extend(changed.map(ToolPart::Text));
        answer
    }
}

/// Takes a card back when nobody waits for its answer any more. One that was answered is gone.
struct Waiting {
    agents: Agents,
    card: String,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let card = std::mem::take(&mut self.card);
        drop(self.agents.ask(move |team| {
            team.take_back(&card);
            Ok(())
        }));
    }
}

impl Team {
    /// Every token is compared in the same time, right or wrong.
    fn session_of(&self, token: &str) -> Option<SessionId> {
        let is_same = |known: &str| {
            let differences = known.bytes().zip(token.bytes()).map(|(a, b)| a ^ b);
            known.len() == token.len() && differences.fold(0, |all, bits| all | bits) == 0
        };
        let open = self
            .sessions
            .iter()
            .filter(|(_, session)| !session.is_closed);
        let found = open
            .filter(|(_, session)| is_same(&session.token))
            .map(|(id, _)| *id);
        found.last()
    }

    fn caller(&self, token: &str) -> Option<ToolCaller> {
        let id = self.session_of(token)?;
        let session = self.sessions.get(&id)?;
        let running = self.member(&session.agent)?.running.as_ref()?;
        let is_its = running.session == id && session.turn.as_ref() == Some(&running.turn);
        if is_its {
            self.caller_of(&session.agent)
        } else {
            None
        }
    }

    pub(super) fn caller_of(&self, agent: &str) -> Option<ToolCaller> {
        let running = self.member(agent)?.running.as_ref()?;
        (!running.is_stopped && !running.is_ending).then(|| ToolCaller {
            agents: self.agents.clone(),
            agent: agent.to_string(),
            turn: running.turn.clone(),
            access: running.access,
            ranges: running.ranges,
            work: running.work.clone(),
            known_changes: running.told_changes,
            copy: None,
            chat_folder: self.folder().unwrap_or_default(),
            is_outside: running.session == OUTSIDE,
            of_client: None,
        })
    }

    pub(super) fn is_open_to(&self, agent: &str, turn: &str) -> bool {
        let running = self
            .member(agent)
            .and_then(|member| member.running.as_ref());
        running.is_some_and(|it| it.turn == turn && !it.is_stopped && !it.is_ending)
    }

    /// Reads the project, or a copy, as the agent knows it, for no turn yet.
    pub(super) fn editor(&self, agent: &str, copy: Option<&CopyInWork>) -> Option<Editor> {
        let member = self.member(agent)?;
        let (seen_to, given) = match copy {
            Some(copy) => {
                let known = member.copies.get(&copy.folder).cloned();
                let known = known.unwrap_or_default();
                (known.seen_to, known.given)
            }
            None => (member.seen_to, member.given.clone()),
        };
        Some(Editor {
            turn: String::new(),
            reader: self.reader(agent),
            seen_to,
            given,
        })
    }

    pub(super) fn opening(&self, copy: Option<&CopyInWork>) -> Option<u64> {
        match copy {
            Some(copy) => Some(copy.opening),
            None => Some(self.loaded.as_ref()?.view.opening),
        }
    }

    fn edit(&mut self, agent: &str, copy: Option<&CopyInWork>, making: Making) -> Option<Edited> {
        let opening = self.opening(copy)?;
        let turn = self.member(agent)?.running.as_ref()?.turn.clone();
        let editor = Editor {
            turn: turn.clone(),
            ..self.editor(agent, copy)?
        };
        let desk = &*self.shared.hosts.desk;
        let edited = on_project(desk, opening, move |session| making(session, &editor))?;
        if let Some(member) = self.member_mut(agent) {
            member.known(copy).1.extend(edited.given);
            if let Some(running) = member.running.as_mut().filter(|_| copy.is_none()) {
                running
                    .added_tracks
                    .extend(edited.added_tracks.iter().cloned());
            }
        }
        if let Some(edit) = &edited.edit {
            match copy {
                Some(copy) => self.note_copy_edit(agent, &turn, copy, edit.clone()),
                None => self.note_edit(agent, edit.clone()),
            }
            self.renew_notes();
            self.save(agent);
            self.publish();
        }
        Some(edited)
    }
}

fn why_not(verdict: Verdict, asked: &str) -> Option<String> {
    let said = match verdict {
        Verdict::Allowed => return None,
        Verdict::Stopped => return Some(STOPPED.to_string()),
        Verdict::TimedOut => "didn't answer",
        Verdict::Refused => "said no",
    };
    Some(format!(
        "Not done: the user {said} to \"{asked}\" (this chat asks before big changes). Don't try it again in this turn; say what you'd change and ask."
    ))
}

fn short_names_failed(bare: &[String]) -> String {
    let names = bare.join(", ");
    let full: Vec<_> = bare
        .iter()
        .map(|name| format!("mcp__uncut__{name}"))
        .collect();
    let (calls, that, it) = match bare.len() {
        1 => ("call", "that call", "it"),
        _ => ("calls", "those calls", "them"),
    };
    format!(
        "Note: your {calls} to {names} by the short name failed (\"No such tool available\") and did nothing. Uncut's tools are called by their full name: {}. Make {that} again with the full name if you still need {it}.",
        full.join(", ")
    )
}
