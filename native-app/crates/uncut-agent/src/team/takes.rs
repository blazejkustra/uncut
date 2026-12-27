//! Recordings of the Mac that the user allowed and the window makes.

use std::time::Duration;

use tokio::sync::oneshot;
use uncut_protocol::Answer;
use uncut_protocol::agent::ScreenTake;

use super::cards::CardAnswer;
use super::{Agents, Team, ToolCaller};

const LATE: &str = "The recording didn't come back in time.";
const STOPPED: &str = "The turn was stopped.";

#[derive(Debug)]
pub(super) struct Expected {
    pub card: String,
    tell: oneshot::Sender<ScreenTake>,
}

impl Agents {
    /// What the window recorded for a card, or why it recorded nothing.
    pub fn screen_take(&self, take: ScreenTake) -> Answer<()> {
        self.ask(move |team| {
            if let Some(expected) = team.forget_take(&take.id) {
                let _ = expected.tell.send(take);
            }
            Ok(())
        })
    }
}

impl Team {
    /// The window records for the card from now on.
    pub(super) fn expect_take(
        &mut self,
        agent: &str,
        card: &str,
    ) -> Option<oneshot::Receiver<ScreenTake>> {
        let member = self.member_mut(agent)?;
        let (tell, taken) = oneshot::channel();
        member.take = Some(Expected {
            card: card.to_string(),
            tell,
        });
        Some(taken)
    }

    /// The window cancels a take that nobody expects any more.
    fn forget_take(&mut self, card: &str) -> Option<Expected> {
        let members = &mut self.loaded.as_mut()?.members;
        let expected = members
            .iter_mut()
            .find_map(|member| member.take.take_if(|it| it.card == card))?;
        self.publish();
        Some(expected)
    }
}

impl ToolCaller {
    /// Waits for the recording that the user allowed.
    pub async fn take(&self, allowed: CardAnswer, longest: Duration) -> Result<ScreenTake, String> {
        let taken = allowed.take.ok_or(STOPPED)?;
        let _expecting = Expecting {
            agents: self.agents.clone(),
            card: allowed.reply.id,
        };
        match tokio::time::timeout(longest, taken).await {
            Ok(Ok(take)) => Ok(take),
            Ok(Err(_)) => Err(STOPPED.to_string()),
            Err(_) => Err(LATE.to_string()),
        }
    }
}

struct Expecting {
    agents: Agents,
    card: String,
}

impl Drop for Expecting {
    fn drop(&mut self) {
        let card = std::mem::take(&mut self.card);
        drop(self.agents.ask(move |team| {
            team.forget_take(&card);
            Ok(())
        }));
    }
}
