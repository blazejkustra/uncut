//! Begins a turn: what its agent is told, and the session it works in.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uncut_model::Project;
use uncut_protocol::Refusal;
use uncut_protocol::agent::{
    AgentImage, AgentProvider, Mention, MentionLabel, Message, Turn, TurnKind, TurnStatus,
};
use uncut_store::iso_now;

use super::Team;
use super::alarms::Alarm;
use super::claude::user_message;
use super::end::Ended;
use super::member::{Held, Member, PendingBlocks, Running, WorkDone};
use super::prepare::Prepared;
use super::send::Accepted;
use crate::focus::{Teammate, team_block};
use crate::hosts::on_project;
use crate::js::head;
use crate::message::{self, Known, calls, directions, lines, mentions};
use crate::notes::{self, Note, note_since};
use crate::permissions::Access;
use crate::session::codex_items::CodexItems;
use crate::session::{SessionId, Setup, codex};
use crate::{claude_skills, models, prompt, refusals};

const MOST_MENTIONS: usize = 50;
const MOST_NAMED_FOLDERS: usize = 16;
/// Ids of sessions count from 1.
const NO_SESSION: SessionId = 0;

/// What the agent is told, and what the chat keeps of it.
struct Composed {
    text: String,
    note: String,
    note_revision: i64,
    mentions: Vec<Mention>,
    pending: Option<PendingBlocks>,
}

impl Team {
    pub(super) fn start_turn(
        &mut self,
        accepted: Accepted,
        prepared: Prepared,
    ) -> Result<String, Refusal> {
        self.look();
        let is_same = self
            .loaded
            .as_ref()
            .is_some_and(|it| it.view.opening == accepted.opening);
        if !is_same || self.member(&accepted.agent).is_none() {
            return Err(refusals::project_was_closed());
        }
        if !accepted.is_compact {
            self.take_named_folders(&accepted.agent, &prepared);
            if let Some(loaded) = &mut self.loaded {
                loaded.plan = Arc::new(prepared.plan.clone());
            }
        }
        let setup = self.setup_of(&accepted, &prepared);
        let session = match self.session_for(&accepted.agent, setup) {
            Ok(session) => session,
            Err(why) => return Ok(self.fail_to_start(&accepted, prepared, why)),
        };
        let composed = self.compose(&accepted, &prepared, session)?;
        let id = accepted.turn.clone();
        self.add_turn(&accepted, prepared, composed, session);
        self.save(&accepted.agent);
        self.publish();
        self.hand_over(&accepted.agent);
        Ok(id)
    }

    /// The message stays in the chat, with the reason. What it had to tell waits for the next one.
    fn fail_to_start(&mut self, accepted: &Accepted, prepared: Prepared, why: String) -> String {
        let composed = Composed {
            mentions: mentioned(&accepted.message),
            ..self.compose_nothing(accepted)
        };
        self.add_turn(accepted, prepared, composed, NO_SESSION);
        self.publish();
        self.finish(&accepted.agent, Ended::failed(why));
        accepted.turn.clone()
    }

    /// The prompt alone.
    fn compose_nothing(&self, accepted: &Accepted) -> Composed {
        Composed {
            text: accepted.message.prompt.clone(),
            note: String::new(),
            note_revision: self
                .member(&accepted.agent)
                .map_or(0, |member| member.seen_to),
            mentions: Vec::new(),
            pending: None,
        }
    }

    /// The first tool that needs one of them asks the user for it.
    fn take_named_folders(&mut self, agent: &str, prepared: &Prepared) {
        let Some(member) = self.member_mut(agent) else {
            return;
        };
        let rights = &mut member.rights;
        for named in prepared
            .named
            .iter()
            .filter(|named| named.problem.is_none())
        {
            let is_known =
                rights.folders.contains(&named.folder) || rights.named.contains(&named.folder);
            if !is_known && rights.named.len() < MOST_NAMED_FOLDERS {
                rights.named.push(named.folder.clone());
            }
        }
    }

    fn setup_of(&self, accepted: &Accepted, prepared: &Prepared) -> Setup {
        let message = &accepted.message;
        let provider = message.provider.unwrap_or_default();
        let own = self.shared.options.environment.own();
        let rights = self.member(&accepted.agent).map(|member| &member.rights);
        let mut folders = rights
            .map(|rights| rights.folders.clone())
            .unwrap_or_default();
        folders.sort();
        let skills = &prepared.installed_skills;
        Setup {
            provider,
            program: prepared.program.clone(),
            model: models::chosen(message.model.as_deref(), provider, own),
            effort: message.effort.map(|effort| effort.as_str()),
            access: message.access.unwrap_or_default().into(),
            folders,
            system_prompt: match provider {
                AgentProvider::Claude => prompt::of_claude(skills, &prepared.claude_skills),
                AgentProvider::Codex => prompt::of_codex(skills),
            },
            claude_skills: prepared.claude_skills.clone(),
        }
    }

    /// The agent's session when it was started the same way, else another one that goes on with
    /// its conversation.
    fn session_for(&mut self, agent: &str, setup: Setup) -> Result<SessionId, String> {
        let live = self.member(agent).and_then(|member| member.session);
        if let Some(id) = live {
            let is_same = self.sessions.get(&id).is_some_and(|session| {
                !session.is_closed && session.setup == setup && session.program.is_listening()
            });
            if is_same {
                return Ok(id);
            }
            self.close(id, false);
        }
        self.start_session(agent, setup)
    }

    fn compose(
        &mut self,
        accepted: &Accepted,
        prepared: &Prepared,
        session: SessionId,
    ) -> Result<Composed, Refusal> {
        if accepted.is_compact {
            return Ok(self.compose_nothing(accepted));
        }
        let (note, note_revision) = self.take_note(&accepted.agent)?;
        let project = self.project()?;
        let known = Known::new(&prepared.brand, &prepared.plan);
        let blocks = match self.known_by(&accepted.agent, session) {
            Some(last) => known.since(last),
            None => known.whole(),
        };
        let prompt = &accepted.message.prompt;
        let called = calls::skills(prompt, &prepared.brand.skill_ids());
        let names = calls::claude_skills(prompt);
        let own_ids = prepared.brand.skill_ids();
        let of_claude = claude_skills::called(&names, &prepared.claude_skills, &own_ids);
        let mentions = mentioned(&accepted.message);
        let member = self
            .member(&accepted.agent)
            .ok_or_else(refusals::no_agent)?;
        let parts = [
            calls::as_words(prompt, &called),
            prepared.brand.called(&called),
            claude_skills::called_block(&of_claude),
            mentions::block(&project, &mentions),
            prepared.folder_block.clone(),
            blocks.clone(),
            directions::block(member.turns.iter().map(|held| &*held.turn)),
            self.team_block(&accepted.agent),
            editor_context(&project, &accepted.message, &note),
            attachments(&accepted.message, prepared),
        ];
        Ok(Composed {
            text: message::join(parts.iter().map(String::as_str)),
            note,
            note_revision,
            mentions,
            pending: Some(PendingBlocks {
                turn: accepted.turn.clone(),
                known,
                lean: blocks,
            }),
        })
    }

    fn project(&self) -> Result<Arc<Project>, Refusal> {
        let loaded = self
            .loaded
            .as_ref()
            .ok_or_else(refusals::project_was_closed)?;
        Ok(Arc::clone(&loaded.view.project))
    }

    /// What others changed since the agent looked last, and the revision that says it.
    fn take_note(&mut self, agent: &str) -> Result<(String, i64), Refusal> {
        let loaded = self
            .loaded
            .as_ref()
            .ok_or_else(refusals::project_was_closed)?;
        let opening = loaded.view.opening;
        let since = self.member(agent).map_or(0, |member| member.seen_to);
        let reader = self.reader(agent);
        let desk = &*self.shared.hosts.desk;
        let noted = on_project(desk, opening, move |session| {
            let note = note_since(session, since, &reader);
            (note, session.revision())
        });
        let (Note { text, shows_all }, revision) =
            noted.ok_or_else(refusals::project_was_closed)?;
        self.look();
        let member = self.member_mut(agent).ok_or_else(refusals::no_agent)?;
        if !text.is_empty() && shows_all && member.carried.is_empty() {
            member.given.insert(revision);
        }
        Ok((notes::join(&member.carried, &text), revision))
    }

    /// What the conversation of a session has been told.
    fn known_by(&self, agent: &str, session: SessionId) -> Option<&Known> {
        let session = self.sessions.get(&session)?;
        if session.resumes.is_none() && !session.has_started {
            return None;
        }
        let member = self.member(agent)?;
        let is_same =
            member.conversation.is_some() && member.told.conversation == member.conversation;
        member.told.known.as_ref().filter(|_| is_same)
    }

    fn team_block(&self, agent: &str) -> String {
        let members = self.loaded.iter().flat_map(|loaded| &loaded.members);
        let as_teammate = |member: &Member| Teammate {
            name: member.info.name.clone(),
            focus: member.info.focus,
            is_working: member.is_busy(),
        };
        let (me, others): (Vec<_>, Vec<_>) = members.partition(|member| member.info.id == agent);
        let others: Vec<_> = others.into_iter().map(as_teammate).collect();
        me.first()
            .map(|me| team_block(&as_teammate(me), &others))
            .unwrap_or_default()
    }

    fn add_turn(
        &mut self,
        accepted: &Accepted,
        prepared: Prepared,
        composed: Composed,
        session: SessionId,
    ) {
        let model = self
            .sessions
            .get(&session)
            .and_then(|session| session.setup.model.clone());
        let revision = self
            .loaded
            .as_ref()
            .map_or(0, |loaded| loaded.view.revision);
        let shell = self.login_shell();
        let Some(member) = self.member_mut(&accepted.agent) else {
            return;
        };
        let message = &accepted.message;
        let labels = composed.mentions.into_iter().map(|mention| MentionLabel {
            kind: mention.kind,
            label: mention.label,
        });
        let names = prepared.pictures.iter().filter_map(|file| file.file_name());
        let names = names.map(|name| name.to_string_lossy().into_owned());
        let turn = Turn {
            id: accepted.turn.clone(),
            prompt: message.prompt.clone(),
            mentions: Some(labels.collect()).filter(|labels: &Vec<_>| !labels.is_empty()),
            note: Some(composed.note).filter(|note| !note.is_empty()),
            images: Some(names.collect()).filter(|names: &Vec<_>| !names.is_empty()),
            model,
            folders: Some(prepared.folders).filter(|folders| !folders.is_empty()),
            started_at: iso_now(),
            finished_at: None,
            status: TurnStatus::Running,
            items: Vec::new(),
            edits: Vec::new(),
            error: None,
            seconds: None,
            undone_at: None,
            spend: None,
            graphics: None,
            cleanup: None,
            kind: accepted.is_compact.then_some(TurnKind::Compact),
            compacted: None,
            redone_at: None,
            agent_id: Some(accepted.agent.clone()),
            thread_start: member.thread_start.clone(),
        };
        member.rights.said.push(message.prompt.clone());
        member.turns.push(Held::new(turn, revision));
        let is_queued = member.queued.as_ref().is_some_and(|queued| {
            uncut_compat::text::trim(&queued.message.prompt) == message.prompt
        });
        if is_queued {
            member.set_queued(None);
        }
        if composed.pending.is_some() {
            member.told.pending = composed.pending;
        }
        member.running = Some(Running {
            turn: accepted.turn.clone(),
            session,
            access: message.access.unwrap_or_default().into(),
            work: CancellationToken::new(),
            is_stopped: false,
            stop_reason: None,
            failure: None,
            is_ending: false,
            message: composed.text,
            images: message.images.clone().unwrap_or_default(),
            ranges: message.ranges.unwrap_or_default(),
            is_delivered: false,
            note_revision: composed.note_revision,
            writing: Default::default(),
            codex_items: CodexItems::of(shell),
            trail: Default::default(),
            limits: Default::default(),
            tools: HashMap::new(),
            announced: Vec::new(),
            bare_calls: Vec::new(),
            added_tracks: BTreeSet::new(),
            grants: HashSet::new(),
            refusals: HashMap::new(),
            work_done: WorkDone::default(),
            is_reminded: false,
            has_gone_on: false,
            plan_news: Default::default(),
            is_usage_old: false,
            shown_uis: 0,
            used: Default::default(),
            started: Instant::now(),
        });
    }

    /// Gives the running turn's message to its session, now or once the program is ready.
    fn hand_over(&mut self, agent: &str) {
        let Some(running) = self
            .member(agent)
            .and_then(|member| member.running.as_ref())
        else {
            return;
        };
        let (id, turn) = (running.session, running.turn.clone());
        let (text, images) = (&running.message, &running.images);
        let is_codex = self
            .sessions
            .get(&id)
            .is_some_and(|session| session.is_codex());
        let input = if is_codex {
            codex::message(text, images)
        } else {
            claude_message(text, images)
        };
        self.alarms.cancel(&Alarm::Idle(id));
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        session.turn = Some(turn);
        if !session.is_ready {
            session.waiting = Some(input);
        } else if is_codex {
            self.start_codex_turn(id, input);
        } else {
            self.say(id, &input);
        }
    }

    /// The turn goes on in another session, because its first one ended before it began.
    pub(super) fn work_in_new_session(&mut self, agent: &str, setup: Setup) {
        let id = match self.start_session(agent, setup) {
            Ok(id) => id,
            Err(why) => return self.finish(agent, Ended::failed(why)),
        };
        if let Some(running) = self
            .member_mut(agent)
            .and_then(|member| member.running.as_mut())
        {
            running.session = id;
        }
        self.hand_over(agent);
    }

    /// The conversation is gone from the computer: the message begins another one, so it has to
    /// tell everything.
    pub(super) fn forget_conversation(&mut self, agent: &str) {
        let Some(member) = self.member_mut(agent) else {
            return;
        };
        member.conversation = None;
        member.context = None;
        member.told.known = None;
        if let (Some(running), Some(pending)) = (&mut member.running, &mut member.told.pending)
            && pending.turn == running.turn
            && !pending.lean.is_empty()
        {
            let whole = pending.known.whole();
            running.message = running.message.replacen(&pending.lean, &whole, 1);
            pending.lean = whole;
        }
        self.save(agent);
    }
}

fn claude_message(text: &str, images: &[AgentImage]) -> Value {
    let images = images.iter().map(|image| {
        let (kind, data) = (image.mime_type.name(), &image.data);
        json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } })
    });
    let text = json!({ "type": "text", "text": text });
    user_message(images.chain([text]).collect())
}

/// What the labels that are still in the text point at.
fn mentioned(message: &Message) -> Vec<Mention> {
    let all = message.mentions.iter().flatten();
    let named = all.filter(|mention| message.prompt.contains(&format!("@{}", mention.label)));
    let named = named.take(MOST_MENTIONS).map(|mention| Mention {
        label: mentions::safe_label(&mention.label),
        id: head(&mention.id, 200),
        ..mention.clone()
    });
    named.collect()
}

fn editor_context(project: &Project, message: &Message, note: &str) -> String {
    let headed = |head: &str, text: String, end: &str| match text.is_empty() {
        true => text,
        false => format!("{head}{text}{end}"),
    };
    let access: Access = message.access.unwrap_or_default().into();
    let selected = message.selected.as_ref().filter(|id| !id.is_empty());
    message::editor_context(&[
        message
            .frame
            .map(|frame| lines::playhead(project, frame))
            .unwrap_or_default(),
        selected
            .map(|id| format!("Selected item: {id}."))
            .unwrap_or_default(),
        headed(
            "Marked sections (redo the NOT OK ones; a LOCKED one must not change, edits that would are refused):\n",
            lines::sections(project),
            "",
        ),
        headed(
            "Locked by the user (edits that change or move these are refused, only the user unlocks): ",
            lines::locks(project),
            ".",
        ),
        lines::review_notes(project),
        lines::access(access, message.provider.unwrap_or_default()),
        notes::shortened(note),
    ])
}

fn attachments(message: &Message, prepared: &Prepared) -> String {
    if prepared.pictures.is_empty() {
        return String::new();
    }
    let images = message.images.iter().flatten().zip(&prepared.pictures);
    let lines: Vec<_> = images
        .map(|(image, file)| format!("{}: {}", head(&image.name, 80), file.display()))
        .collect();
    format!(
        "<attachments>\nThe attached images are also saved as files (brand_write logos and media_import take these paths):\n{}\n</attachments>",
        lines.join("\n")
    )
}
