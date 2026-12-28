//! A file that one of Uncut's tools shows to the agent: the rules for the agent's own Read count
//! for it, so that no tool is a way around them.

use serde_json::json;
use uncut_protocol::agent::PermissionAsk;

use super::Team;
use super::asks::Asks;
use super::cards::{Patience, Verdict};
use super::permits::{HIDDEN, STOPPED, give};
use super::tools::ToolCaller;
use crate::permissions::{self, Card, Decision, hide_secrets};

const READ: &str = "Read";

impl ToolCaller {
    /// Why the agent may not see a file. None when it may, by the rules or because the user just
    /// said so.
    pub(crate) async fn why_not_read(&self, path: &str) -> Option<String> {
        let input = json!({ "file_path": path });
        let decided = self.with_turn(move |team, agent| team.decide_reading(agent, &input));
        match decided.await {
            None => Some(STOPPED.to_string()),
            Some(Decision::Allow { .. }) => None,
            Some(Decision::Deny(why)) => Some(why),
            Some(Decision::Ask(card)) => self.ask_to_read(card).await,
        }
    }

    /// Why no answer of the user would let the agent read a file, as its keys or an app's own data.
    pub(crate) async fn why_never_read(&self, path: &str) -> Option<String> {
        let input = json!({ "file_path": path });
        let decided = self.with_turn(move |team, agent| team.decide_reading(agent, &input));
        match decided.await {
            None => Some(STOPPED.to_string()),
            Some(Decision::Deny(why)) => Some(why),
            Some(_) => None,
        }
    }

    async fn ask_to_read(&self, card: Card) -> Option<String> {
        let target = hide_secrets(&card.target);
        let hidden = (target != card.target).then(|| HIDDEN.to_string());
        let why: Vec<_> = card.why.iter().cloned().chain(hidden).collect();
        let question = format!("{}: {target}", card.title);
        let shown = PermissionAsk {
            tool: READ.to_string(),
            target,
            why: Some(why.join(" ")).filter(|why| !why.is_empty()),
            always: card.grant.is_some(),
        };
        let asked = self.ask(
            Asks::Read,
            &card.title,
            Patience::Permission,
            move |approval| {
                approval.permission = Some(shown);
            },
        );
        let answer = match asked.await {
            Ok(answer) => answer,
            Err(why) => return Some(why),
        };
        let said = match answer.verdict {
            Verdict::Stopped => return Some(STOPPED.to_string()),
            Verdict::Refused => "said no",
            Verdict::TimedOut => "didn't answer",
            Verdict::Allowed => {
                let is_for_good = answer.reply.always == Some(true);
                self.with_turn(move |team, agent| team.allow_reading(agent, card, is_for_good))
                    .await;
                return None;
            }
        };
        let refusal = format!(
            "Not done: the user {said} to \"{question}\". Don't try it again in this turn, with this tool or another (Read, Bash); say what you wanted to do and why."
        );
        let remembered = refusal.clone();
        self.with_turn(move |team, agent| team.refuse_reading(agent, card, remembered))
            .await;
        Some(refusal)
    }
}

impl Team {
    fn decide_reading(&self, agent: &str, input: &serde_json::Value) -> Decision {
        let running = self
            .member(agent)
            .and_then(|member| member.running.as_ref());
        let Some(running) = running else {
            return Decision::Deny(STOPPED.to_string());
        };
        let decision = self.judge_with(agent, running.session, |scope| {
            permissions::decide(READ, input, scope)
        });
        match &decision {
            Decision::Ask(card) => match self.refused_before(agent, card) {
                Some(refusal) => Decision::Deny(refusal),
                None => decision,
            },
            _ => decision,
        }
    }

    fn allow_reading(&mut self, agent: &str, card: Card, is_for_good: bool) {
        let Some(member) = self.member_mut(agent) else {
            return;
        };
        if is_for_good && let Some(grant) = card.grant {
            give(member, grant);
        }
        if let (Some(running), Some(key)) = (&mut member.running, card.turn_key) {
            running.grants.insert(key);
        }
    }

    fn refuse_reading(&mut self, agent: &str, card: Card, refusal: String) {
        let running = self
            .member_mut(agent)
            .and_then(|member| member.running.as_mut());
        if let (Some(running), Some(key)) = (running, card.turn_key) {
            running.refusals.insert(key, refusal);
        }
    }
}
