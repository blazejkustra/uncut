//! A finished check in one line, with its rounds inside.

use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Chat;
use super::thread::go_to;
use crate::agent::{Critic, CriticStatus, Finding, Order, Round, Turn};
use crate::assets::Icon;
use crate::number::clock;
use crate::parts::{Button, Look as _, icon, ring, thumbnail, words};
use crate::theme;

fn line_of(critic: &Critic) -> String {
    let left = critic.rounds.last().map_or(0, |round| {
        let open = round.findings.iter();
        open.filter(|it| it.is_required && !it.is_intended).count()
    });
    match (critic.status, left) {
        (CriticStatus::Running, _) => format!("Critic, round {}", critic.rounds.len() + 1),
        (CriticStatus::Passed, _) => format!("Critic passed on round {}", critic.rounds.len()),
        (CriticStatus::ToFix, 1) => "1 thing to fix".to_string(),
        (CriticStatus::ToFix, many) => format!("{many} things to fix"),
    }
}

impl Chat {
    pub(super) fn critic(
        &self,
        turn: &Arc<Turn>,
        at: usize,
        critic: &Critic,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("{}-critic-{at}", turn.id);
        let is_open = self.models.talk.read(cx).is_open(&id);
        let mark = match critic.status {
            CriticStatus::Running => None,
            CriticStatus::Passed => Some(icon(Icon::Check, 14.0, theme::OK)),
            CriticStatus::ToFix => Some(icon(Icon::Warning, 14.0, theme::WARNING)),
        };
        let line = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .children(mark)
            .child(self.fold(id, line_of(critic), theme::BODY, theme::TEXT_2, cx));
        let rounds = critic.rounds.iter().enumerate().rev();
        let rounds: Vec<_> = rounds
            .filter(|_| is_open)
            .map(|(index, round)| self.round(turn, index, round, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(line)
            .children(rounds)
            .into_any_element()
    }

    fn round(
        &self,
        turn: &Arc<Turn>,
        index: usize,
        round: &Round,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scores = round.scores.iter().map(|(name, score)| {
            div()
                .flex()
                .gap(px(5.0))
                .child(words(name.clone(), theme::SMALL, theme::TEXT_3))
                .child(words(score.to_string(), theme::SMALL, theme::TEXT_2).figures())
        });
        let findings = round.findings.iter();
        let findings: Vec<_> = findings.map(|it| self.finding(turn, it, cx)).collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                words(format!("Round {}", index + 1), theme::SMALL, theme::TEXT_2)
                    .font_weight(theme::MEDIUM),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(14.0))
                    .gap_y(px(2.0))
                    .children(scores),
            )
            .children(findings)
            .into_any_element()
    }

    fn finding(&self, turn: &Arc<Turn>, finding: &Finding, cx: &mut Context<Self>) -> AnyElement {
        let fps = self.models.transport.read(cx).fps();
        let picture = finding.picture.as_ref().and_then(|(media, at)| {
            let pictures = self.models.pictures.clone();
            pictures.update(cx, |pictures, cx| pictures.frame(media, *at, 90, cx))
        });
        let models = self.models.clone();
        let frame = finding.seconds.map(|seconds| (seconds * fps).round());
        let time = frame.map(|frame| {
            div()
                .id("time")
                .role(Role::Link)
                .aria_label(format!("Go to {}", clock(frame / fps)))
                .tab_index(0)
                .rounded(theme::RADIUS_CLIP)
                .cursor_pointer()
                .focus_visible(ring)
                .on_click(move |_, _, cx| go_to(&models, Some(frame), None, cx))
                .child(words(clock(frame / fps), theme::SMALL, theme::ACCENT).figures())
        });
        let kind = match (finding.is_intended, finding.is_required) {
            (true, _) => "Left as intended",
            (false, true) => "Required",
            (false, false) => "Optional",
        };
        let order = Order::Intended {
            turn: turn.id.clone(),
            finding: finding.id.clone(),
            is_intended: !finding.is_intended,
        };
        let talk = self.models.talk.clone();
        let (name, spoken) = match finding.is_intended {
            false => ("Intended", "Intended, the critic leaves it"),
            true => ("Take back", "The critic looks at it again"),
        };
        let intended = Button::quiet("intended", name)
            .named(spoken)
            .size(theme::SMALL)
            .height(20.0)
            .padding(4.0)
            .colour(theme::TEXT_3)
            .on_press(move |_, _, cx| talk.read(cx).order(order.clone()));
        let facts = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .children(time)
            .child(words(kind, theme::SMALL, theme::TEXT_3))
            .child(intended);
        div()
            .id(SharedString::from(format!("finding-{}", finding.id)))
            .flex()
            .gap(px(10.0))
            .when(finding.is_intended, |it| it.opacity(0.5))
            .children(picture.map(|picture| thumbnail(picture, 64.0, 36.0)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .min_w_0()
                    .child(
                        words(finding.text.clone(), theme::SMALL, theme::TEXT_2)
                            .whitespace_normal(),
                    )
                    .child(facts),
            )
            .into_any_element()
    }
}
