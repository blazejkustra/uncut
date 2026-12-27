//! Cards: what a turn waits for the user with. They queue, and the first one is asked first.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::oneshot;
use uncut_protocol::Answer;
use uncut_protocol::agent::{Approval, CardAccepted, CardReply, ScreenTake};
use uncut_store::iso;

use super::alarms::Alarm;
use super::permits::Permit;
use super::{Agents, Team};
use crate::permissions;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    Refused,
    TimedOut,
    /// The turn ended first.
    Stopped,
}

#[derive(Debug)]
pub struct CardAnswer {
    pub verdict: Verdict,
    /// What the user chose, when it is their answer.
    pub reply: CardReply,
    /// Where the recording arrives that the user allowed.
    pub(super) take: Option<oneshot::Receiver<ScreenTake>>,
}

impl CardAnswer {
    pub(super) fn new(verdict: Verdict, reply: CardReply) -> Self {
        Self {
            verdict,
            reply,
            take: None,
        }
    }
}

#[derive(Debug)]
pub(super) struct Card {
    pub shown: Approval,
    /// How long it waits once it is the first one.
    pub wait: Option<Duration>,
    pub purpose: Purpose,
}

#[derive(Debug)]
pub(super) enum Purpose {
    /// An agent's own tool waits for it.
    Permission(Box<PermitAsked>),
    /// One of Uncut's tools does.
    Tool(oneshot::Sender<CardAnswer>),
}

#[derive(Debug)]
pub(super) struct PermitAsked {
    pub permit: Permit,
    /// What the user allows with a yes.
    pub card: permissions::Card,
}

/// How long a card may wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Patience {
    /// About money or a big change.
    Approval,
    /// The user may think a question or a storyboard over.
    Question,
    /// Of a file or folder, for as long as the user is away.
    Permission,
}

impl Agents {
    pub fn approve(&self, reply: CardReply) -> Answer<CardAccepted> {
        self.ask(move |team| {
            let accepted = team.answer(reply);
            Ok(CardAccepted { accepted })
        })
    }
}

pub(super) fn new_card(turn: &str, text: impl Into<String>) -> Approval {
    Approval {
        id: uuid::Uuid::new_v4().to_string(),
        turn_id: turn.to_string(),
        text: text.into(),
        estimate: 0.0,
        until: None,
        screen: None,
        edit: None,
        question: None,
        storyboard: None,
        brand: None,
        permission: None,
        boot: None,
    }
}

fn in_a_while(wait: Duration) -> String {
    let at = SystemTime::now() + wait;
    let since = at.duration_since(UNIX_EPOCH).unwrap_or_default();
    iso(since.as_millis().try_into().unwrap_or(i64::MAX))
}

impl Team {
    pub(super) fn show(&mut self, agent: &str, card: Card) {
        if let Some(member) = self.member_mut(agent) {
            member.cards.push_back(card);
        }
        self.start_clock(agent);
        self.publish();
    }

    /// The first card's time runs from the moment it is the first.
    pub(super) fn start_clock(&mut self, agent: &str) {
        let card = self
            .member_mut(agent)
            .and_then(|member| member.cards.front_mut());
        let Some(card) = card.filter(|card| card.shown.until.is_none()) else {
            return;
        };
        if let Some(wait) = card.wait {
            card.shown.until = Some(in_a_while(wait));
            let alarm = Alarm::Card(card.shown.id.clone());
            self.set_alarm(wait, alarm);
        }
    }

    /// False when no such card waits.
    fn answer(&mut self, reply: CardReply) -> bool {
        let verdict = if reply.allow {
            Verdict::Allowed
        } else {
            Verdict::Refused
        };
        let id = reply.id.clone();
        self.settle_card(&id, CardAnswer::new(verdict, reply))
    }

    pub(super) fn card_timed_out(&mut self, id: &str) {
        let answer = CardAnswer::new(Verdict::TimedOut, CardReply::default());
        self.settle_card(id, answer);
    }

    fn settle_card(&mut self, id: &str, mut answer: CardAnswer) -> bool {
        let Some((agent, card)) = self.take_card(id) else {
            return false;
        };
        match card.purpose {
            Purpose::Permission(asked) => {
                self.settle_permit(&agent, asked.permit, asked.card, &answer);
            }
            Purpose::Tool(tell) => {
                if card.shown.screen.is_some() && answer.verdict == Verdict::Allowed {
                    answer.take = self.expect_take(&agent, id);
                }
                let _ = tell.send(answer);
            }
        }
        self.review_permits(&agent);
        self.start_clock(&agent);
        self.publish();
        true
    }

    /// The call that showed it was given up.
    pub(super) fn take_back(&mut self, id: &str) {
        if let Some((agent, _)) = self.take_card(id) {
            self.start_clock(&agent);
            self.publish();
        }
    }

    fn take_card(&mut self, id: &str) -> Option<(String, Card)> {
        self.alarms.cancel(&Alarm::Card(id.to_string()));
        let members = &mut self.loaded.as_mut()?.members;
        members.iter_mut().find_map(|member| {
            let place = member.cards.iter().position(|card| card.shown.id == id)?;
            Some((member.info.id.clone(), member.cards.remove(place)?))
        })
    }

    /// No card outlives its turn.
    pub(super) fn drop_cards(&mut self, agent: &str) {
        let cards = self.member_mut(agent).map(|member| {
            member.take = None;
            std::mem::take(&mut member.cards)
        });
        for card in cards.into_iter().flatten() {
            self.alarms.cancel(&Alarm::Card(card.shown.id));
            match card.purpose {
                Purpose::Permission(asked) => self.refuse(&asked.permit, super::permits::STOPPED),
                Purpose::Tool(tell) => {
                    let answer = CardAnswer::new(Verdict::Stopped, CardReply::default());
                    let _ = tell.send(answer);
                }
            }
        }
    }
}
