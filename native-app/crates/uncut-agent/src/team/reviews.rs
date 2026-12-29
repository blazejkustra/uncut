//! What a turn needs to have its film judged: the rounds so far and the row of the critic in the
//! chat.

use uncut_protocol::agent::{AgentProvider, ItemCard, ItemKind, TurnItem};

use super::member::Reviewed;
use super::tools::ToolCaller;
use crate::critic::Program;
use crate::js::head;

fn started_at(card: &ItemCard) -> Option<&str> {
    card.critic.as_ref().map(|run| run.started_at.as_str())
}

/// The rounds of a turn.
#[derive(Clone, Debug, Default)]
pub struct Rounds {
    /// Of the part that is judged now.
    pub of_part: Vec<Reviewed>,
    pub in_all: usize,
    pub graphic_writes: usize,
}

impl ToolCaller {
    pub async fn rounds(&self, part: String) -> Rounds {
        let part = self.part_here(part);
        let rounds = self.with_running(move |running| {
            let reviews = &running.used.reviews;
            Rounds {
                of_part: reviews.get(&part).cloned().unwrap_or_default(),
                in_all: reviews.values().map(Vec::len).sum(),
                graphic_writes: running.work_done.graphic_writes,
            }
        });
        rounds.await.unwrap_or_default()
    }

    pub async fn count_round(&self, part: String, round: Reviewed) {
        let part = self.part_here(part);
        self.with_running(move |running| {
            running.work_done.reviews += 1;
            running.used.reviews.entry(part).or_default().push(round);
        })
        .await;
    }

    /// The Claude Code that judges. It uses the model of the chat when that is Claude's too.
    pub async fn critic(&self) -> Result<Program<'_>, String> {
        let shared = &self.agents.shared;
        let model = self.with_turn(|team, agent| {
            let session = team.member(agent)?.running.as_ref()?.session;
            let setup = &team.sessions.get(&session)?.setup;
            let is_claude = setup.provider == AgentProvider::Claude;
            setup.model.clone().filter(|_| is_claude)
        });
        let model = model.await.flatten();
        let path = shared.program(AgentProvider::Claude);
        Ok(Program {
            path: path.map_err(|refusal| refusal.message)?,
            environment: &shared.options.environment,
            model,
        })
    }

    /// Puts the critic's row into the chat, or changes the one that is still running.
    pub async fn show_round(&self, card: ItemCard) {
        self.with_turn(move |team, agent| {
            if let Some(member) = team.member_mut(agent) {
                member.change_running(|_, turn| {
                    let text = card.critic.as_ref().map(|run| run.line.clone());
                    let start = started_at(&card).map(str::to_string);
                    let is_its = |item: &&mut TurnItem| {
                        let shown = item.card.as_deref().and_then(started_at);
                        shown.is_some() && shown == start.as_deref()
                    };
                    let row = turn.items.iter_mut().rev().find(is_its);
                    let item = TurnItem {
                        card: Some(Box::new(card)),
                        ..TurnItem::text(ItemKind::Card, head(&text.unwrap_or_default(), 300))
                    };
                    match row {
                        Some(row) => *row = item,
                        None => turn.items.push(item),
                    }
                });
            }
            team.save(agent);
            team.publish();
        })
        .await;
    }
}
