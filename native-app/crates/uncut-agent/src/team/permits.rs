//! Whether an agent's own tool may run: decided by the rules, else by the user on a card. Every
//! request is answered, unless the agent took it back.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{Value, json};
use uncut_protocol::agent::PermissionAsk;

use super::Team;
use super::cards::{Card, CardAnswer, PermitAsked, Purpose, Verdict, new_card};
use super::member::Member;
use crate::js::{head, text_at};
use crate::permissions::{
    self, Decision, RealDisk, Run, Scope, claude_folders, decide_run, hide_secrets, real,
};
use crate::session::SessionId;

pub(super) const STOPPED: &str = "Not done: the turn was stopped.";
const NO_TURN: &str = "Not done: no turn is running in Uncut.";
pub(super) const HIDDEN: &str = "Secret-looking text is hidden here.";
const MOST_FOLDERS: usize = 16;

/// A tool that waits for a yes.
#[derive(Clone, Debug)]
pub(super) struct Permit {
    pub session: SessionId,
    /// The agent's name for its question.
    pub key: String,
    pub tool: String,
    pub input: Value,
    pub question: Question,
}

/// Who asked, and how they are answered.
#[derive(Clone, Debug)]
pub(super) enum Question {
    Claude {
        call: Option<String>,
    },
    CodexCommand {
        id: Value,
        folder: Option<String>,
        /// What it asks for beside running.
        wants: Option<String>,
    },
    /// One file of a change. The others are asked after it, and all of them have to be allowed.
    CodexFiles {
        id: Value,
        others: Vec<String>,
    },
}

impl Team {
    pub(super) fn permit(&mut self, permit: Permit) {
        let agent = self
            .sessions
            .get(&permit.session)
            .map(|session| session.agent.clone());
        let Some(agent) = agent.filter(|agent| self.is_working_in(agent, permit.session)) else {
            return self.refuse(&permit, NO_TURN);
        };
        match self.judge(&agent, &permit) {
            Decision::Allow { input } => self.allow(permit, input),
            Decision::Deny(message) => self.refuse(&permit, &message),
            Decision::Ask(card) => match self.refused_before(&agent, &card) {
                Some(refusal) => self.refuse(&permit, &refusal),
                None => self.ask_for(&agent, permit, card),
            },
        }
    }

    fn is_working_in(&self, agent: &str, session: SessionId) -> bool {
        let running = self
            .member(agent)
            .and_then(|member| member.running.as_ref());
        running.is_some_and(|running| {
            running.session == session && !running.is_stopped && !running.is_ending
        })
    }

    pub(super) fn refused_before(&self, agent: &str, card: &permissions::Card) -> Option<String> {
        let running = self.member(agent)?.running.as_ref()?;
        running.refusals.get(card.turn_key.as_ref()?).cloned()
    }

    fn judge(&self, agent: &str, permit: &Permit) -> Decision {
        self.judge_with(agent, permit.session, |scope| match &permit.question {
            Question::CodexCommand { folder, wants, .. } => {
                let run = Run {
                    command: text_at(&permit.input, "command"),
                    folder: folder.as_deref(),
                    wants: wants.as_deref(),
                };
                decide_run(&run, scope)
            }
            Question::Claude { .. } | Question::CodexFiles { .. } => {
                permissions::decide(&permit.tool, &permit.input, scope)
            }
        })
    }

    pub(super) fn judge_with(
        &self,
        agent: &str,
        session: SessionId,
        decide: impl FnOnce(&Scope) -> Decision,
    ) -> Decision {
        let (Some(member), Some(folder)) = (self.member(agent), self.folder()) else {
            return Decision::Deny(NO_TURN.to_string());
        };
        let Some(running) = &member.running else {
            return Decision::Deny(NO_TURN.to_string());
        };
        let options = &self.shared.options;
        let home = options.environment.home().display().to_string();
        let folder = folder.display().to_string();
        let set = options.environment.own().text("CLAUDE_CONFIG_DIR");
        let session = self.sessions.get(&session);
        let mut sanctioned = self.shared.sanctioned(&folder, &home);
        sanctioned.extend(
            session
                .into_iter()
                .flat_map(|session| session.skill_folders()),
        );
        let rights = &member.rights;
        let grants: HashSet<_> = rights.grants.union(&running.grants).cloned().collect();
        let secrets: Vec<_> = rights.secrets.iter().cloned().collect();
        let scope = Scope {
            access: running.access,
            project: &real(&folder, &folder, &home, &RealDisk),
            home: &home,
            roots: &rights.folders,
            sanctioned: &sanctioned,
            candidates: &rights.named,
            grants: &grants,
            is_web_used: rights.is_web_used,
            tainted: &secrets,
            claude_folders: &claude_folders(set, &home, &RealDisk),
            data_folder: options.data_folder.to_str(),
            disk: &RealDisk,
            is_film_media: &|path| self.is_film_media(agent, path, &home),
        };
        decide(&scope)
    }

    fn ask_for(&mut self, agent: &str, permit: Permit, card: permissions::Card) {
        let turn = self
            .member(agent)
            .and_then(|member| member.running.as_ref());
        let turn = turn.map(|running| running.turn.clone()).unwrap_or_default();
        let target = hide_secrets(&card.target);
        let hidden = (target != card.target).then(|| HIDDEN.to_string());
        let why: Vec<_> = card.why.iter().cloned().chain(hidden).collect();
        let mut shown = new_card(&turn, &card.title);
        shown.permission = Some(PermissionAsk {
            tool: permit.tool.clone(),
            target,
            why: Some(why.join(" ")).filter(|why| !why.is_empty()),
            always: card.grant.is_some(),
        });
        let card = Card {
            shown,
            wait: self.shared.times.permission,
            purpose: Purpose::Permission(Box::new(PermitAsked { permit, card })),
        };
        self.show(agent, card);
    }

    /// The user answered, or nobody did in time.
    pub(super) fn settle_permit(
        &mut self,
        agent: &str,
        permit: Permit,
        card: permissions::Card,
        answer: &CardAnswer,
    ) {
        let Some(member) = self.member_mut(agent) else {
            return self.refuse(&permit, STOPPED);
        };
        if answer.verdict == Verdict::Allowed {
            let input = card.input;
            if answer.reply.always == Some(true)
                && let Some(grant) = card.grant
            {
                give(member, grant);
            }
            if let (Some(running), Some(key)) = (&mut member.running, card.turn_key) {
                running.grants.insert(key);
            }
            return self.allow(permit, input);
        }
        let said = match answer.verdict {
            Verdict::TimedOut => "didn't answer",
            _ => "said no",
        };
        let asked = format!("{}: {}", card.title, head(&hide_secrets(&card.target), 200));
        let refusal = format!(
            "Not done: the user {said} to \"{asked}\". Don't try it again in this turn, with this tool or another (Read, Bash); say what you wanted to do and why."
        );
        if let (Some(running), Some(key)) = (&mut member.running, card.turn_key) {
            running.refusals.insert(key, refusal.clone());
        }
        self.refuse(&permit, &refusal);
    }

    /// An answer may settle the cards behind it too.
    pub(super) fn review_permits(&mut self, agent: &str) {
        while let Some((permit, decision)) = self.settled_permit(agent) {
            match decision {
                Decision::Allow { input } => self.allow(permit, input),
                Decision::Deny(message) => self.refuse(&permit, &message),
                Decision::Ask(_) => return,
            }
        }
    }

    fn settled_permit(&mut self, agent: &str) -> Option<(Permit, Decision)> {
        let cards = self.member(agent)?.cards.iter();
        let settled = cards.enumerate().find_map(|(place, card)| {
            let Purpose::Permission(asked) = &card.purpose else {
                return None;
            };
            let permit = &asked.permit;
            let decision = match self.judge(agent, permit) {
                Decision::Ask(card) => Decision::Deny(self.refused_before(agent, &card)?),
                decision => decision,
            };
            Some((place, permit.clone(), decision))
        });
        let (place, permit, decision) = settled?;
        self.member_mut(agent)?.cards.remove(place);
        Some((permit, decision))
    }

    /// The agent doesn't wait for these any more. They get no answer.
    pub(super) fn forget_permits(&mut self, session: SessionId, is_gone: impl Fn(&str) -> bool) {
        let agent = self
            .sessions
            .get(&session)
            .map(|session| session.agent.clone());
        let Some(agent) = agent else {
            return;
        };
        let Some(member) = self.member_mut(&agent) else {
            return;
        };
        let before = member.cards.len();
        member.cards.retain(|card| match &card.purpose {
            Purpose::Permission(asked) => {
                asked.permit.session != session || !is_gone(&asked.permit.key)
            }
            Purpose::Tool(_) => true,
        });
        if member.cards.len() != before {
            self.start_clock(&agent);
            self.publish();
        }
    }

    fn allow(&mut self, permit: Permit, input: Option<Value>) {
        let Permit {
            session,
            key,
            tool,
            input: asked,
            question,
        } = permit;
        match question {
            Question::Claude { call } => {
                let input = input.unwrap_or(asked);
                let answer = json!({ "behavior": "allow", "updatedInput": input });
                self.answer_claude(session, &key, call.as_deref(), answer);
            }
            Question::CodexCommand { id, .. } => self.answer_codex(session, &id, "accept"),
            Question::CodexFiles { id, mut others } => match others.pop() {
                None => self.answer_codex(session, &id, "accept"),
                Some(next) => self.permit(Permit {
                    session,
                    key,
                    tool,
                    input: json!({ "file_path": next }),
                    question: Question::CodexFiles { id, others },
                }),
            },
        }
    }

    pub(super) fn refuse(&mut self, permit: &Permit, message: &str) {
        match &permit.question {
            Question::Claude { call } => {
                let answer = json!({ "behavior": "deny", "message": message });
                self.answer_claude(permit.session, &permit.key, call.as_deref(), answer);
            }
            Question::CodexCommand { id, .. } | Question::CodexFiles { id, .. } => {
                self.answer_codex(permit.session, id, "decline");
            }
        }
    }

    fn answer_claude(
        &mut self,
        session: SessionId,
        request: &str,
        call: Option<&str>,
        mut answer: Value,
    ) {
        if let Some(call) = call {
            answer["toolUseID"] = call.into();
        }
        let response = json!({ "subtype": "success", "request_id": request, "response": answer });
        self.say(
            session,
            &json!({ "type": "control_response", "response": response }),
        );
    }

    fn answer_codex(&mut self, session: SessionId, id: &Value, decision: &str) {
        self.say(
            session,
            &json!({ "id": id, "result": { "decision": decision } }),
        );
    }
}

/// "Always for this session". A folder is one the agent may work in from now on.
pub(super) fn give(member: &mut Member, grant: String) {
    let Some(folder) = grant.strip_prefix("Root:") else {
        member.rights.grants.insert(grant);
        return;
    };
    let folders = &mut member.rights.folders;
    if folders.len() < MOST_FOLDERS && !folders.iter().any(|known| known == folder) {
        folders.push(folder.to_string());
    }
}

impl super::Shared {
    /// Folders that Uncut itself points the agent at. A kits folder that is a link opens nothing.
    fn sanctioned(&self, project: &str, home: &str) -> Vec<String> {
        let real = |path: &Path| real(&path.display().to_string(), project, home, &RealDisk);
        let libraries = self.options.graphic_libraries.as_deref().map(real);
        let brand = self.options.data_folder.join("brand");
        let kits = real(&brand.join("kits"));
        let is_there = kits == format!("{}/kits", real(&brand));
        libraries
            .into_iter()
            .chain(is_there.then_some(kits))
            .collect()
    }
}
