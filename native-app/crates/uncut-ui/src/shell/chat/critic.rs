//! A finished check in one line, with its rounds inside.

use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Rgba, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::Chat;
use super::plan::still;
use super::thread::go_to;
use crate::agent::{Critic, CriticStatus, Finding, Fix, Order, Round, Turn};
use crate::assets::Icon;
use crate::number::clock;
use crate::parts::{Button, Look as _, icon, ring, words};
use crate::theme;

const MOST_NEWS: usize = 4;
const MARK: f32 = 14.0;

fn line_of(critic: &Critic) -> String {
    let left = critic.rounds.last().map_or(0, |round| {
        let open = round.findings.iter();
        open.filter(|it| it.is_required && !it.is_intended).count()
    });
    match (critic.status, left) {
        (CriticStatus::Running, _) => format!("Critic, round {}", critic.rounds.len() + 1),
        (CriticStatus::Passed, _) => {
            let round = critic.rounds.last().map_or(1, |round| round.number);
            format!("Critic passed on round {round}")
        }
        (CriticStatus::ToFix, 0) => "Not good enough for the critic yet".to_string(),
        (CriticStatus::ToFix, 1) => "1 thing to fix".to_string(),
        (CriticStatus::ToFix, many) => format!("{many} things to fix"),
    }
}

fn name_of(round: &Round) -> String {
    match &round.part {
        Some(part) => format!("Round {}, {part}", round.number),
        None => format!("Round {}", round.number),
    }
}

/// What the agent changed, and whether the critic agrees.
fn fix(fix: &Fix) -> AnyElement {
    match fix.is_seen {
        true => told(Icon::Check, theme::OK, format!("Fixed: {}", fix.text)),
        false => told(
            Icon::Warning,
            theme::WARNING,
            format!("Not fixed yet: {}", fix.text),
        ),
    }
}

/// What was fixed so far and what the last round still asks for.
fn news(critic: &Critic) -> Vec<AnyElement> {
    let fixes = critic.rounds.iter().flat_map(|round| &round.fixes);
    let fixed = fixes.filter(|fix| fix.is_seen).map(fix);
    let last = critic.rounds.last();
    let last = last.filter(|_| critic.status != CriticStatus::Passed);
    let open = last.into_iter().flat_map(|round| &round.findings);
    let open = open.filter(|it| it.is_required && !it.is_intended);
    let open = open.map(|it| {
        told(
            Icon::Warning,
            theme::WARNING,
            format!("To fix: {}", it.text),
        )
    });
    let mut news: Vec<_> = open.chain(fixed).collect();
    let more = news.len().saturating_sub(MOST_NEWS);
    if more > 0 {
        news.truncate(MOST_NEWS);
        let more = words(format!("And {more} more"), theme::SMALL, theme::TEXT_3);
        news.push(more.into_any_element());
    }
    news
}

fn told(name: Icon, ink: Rgba, text: String) -> AnyElement {
    div()
        .id(SharedString::from(text.clone()))
        .role(Role::Note)
        .aria_label(text.clone())
        .flex()
        .gap(px(6.0))
        .child(div().pt(px(1.0)).child(icon(name, MARK, ink)))
        .child(
            words(text, theme::SMALL, theme::TEXT_2)
                .whitespace_normal()
                .flex_1()
                .min_w_0(),
        )
        .into_any_element()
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
            CriticStatus::Passed => Some(icon(Icon::Check, MARK, theme::OK)),
            CriticStatus::ToFix => Some(icon(Icon::Warning, MARK, theme::WARNING)),
        };
        let line = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .children(mark)
            .child(self.fold(id, line_of(critic), theme::BODY, theme::TEXT_2, cx));
        let about = critic.line.clone().map(|line| {
            words(line.clone(), theme::SMALL, theme::TEXT_3)
                .id("critic-line")
                .role(Role::Status)
                .aria_label(line)
                .whitespace_normal()
                .mt(px(-8.0))
                .when(critic.status != CriticStatus::Running, |it| {
                    it.pl(px(MARK + 6.0))
                })
        });
        let rounds = critic.rounds.iter().rev();
        let rounds: Vec<_> = rounds
            .filter(|_| is_open)
            .map(|round| self.round(turn, round, cx))
            .collect();
        let news = if is_open { Vec::new() } else { news(critic) };
        let news = (!news.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .mt(px(-6.0))
                .children(news)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(line)
            .children(about)
            .children(news)
            .children(rounds)
            .into_any_element()
    }

    fn round(&self, turn: &Arc<Turn>, round: &Round, cx: &mut Context<Self>) -> AnyElement {
        let scores = round.scores.iter().map(|(name, score)| {
            div()
                .flex()
                .gap(px(5.0))
                .child(words(name.clone(), theme::SMALL, theme::TEXT_3))
                .child(words(score.to_string(), theme::SMALL, theme::TEXT_2).figures())
        });
        let fixes = round.fixes.iter().map(fix);
        let findings = round.findings.iter();
        let findings: Vec<_> = findings.map(|it| self.finding(turn, it, cx)).collect();
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(words(name_of(round), theme::SMALL, theme::TEXT_2).font_weight(theme::MEDIUM))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(14.0))
                    .gap_y(px(2.0))
                    .children(scores),
            )
            .children(fixes)
            .children(findings)
            .into_any_element()
    }

    fn finding(&self, turn: &Arc<Turn>, finding: &Finding, cx: &mut Context<Self>) -> AnyElement {
        let fps = self.models.transport.read(cx).fps();
        let picture = finding.picture.as_ref();
        let picture = picture.map(|picture| still(&self.models, picture, (96.0, 54.0), cx));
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
        let kind = match (finding.is_intended, finding.is_back, finding.is_required) {
            (true, _, _) => "Left as intended",
            (_, true, _) => "Came back after a fix",
            (_, _, true) => "Required",
            _ => "Optional",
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
            .role(Role::Note)
            .aria_label(finding.text.clone())
            .flex()
            .gap(px(10.0))
            .when(finding.is_intended, |it| it.opacity(0.5))
            .children(picture)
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
