//! One turn: your message, what the agent wrote and did, and what came of it.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px, relative,
};
use gpui_kit::component::text::TextView;

use super::head::dot;
use super::{Chat, LONG_STEP, SIDE};
use crate::agent::{
    Chip, ChipKind, Note, Offer, Order, Piece, Step, StepStatus, Turn, TurnStatus, whole_words,
};
use crate::assets::Icon;
use crate::desk::Models;
use crate::menus::{open_text_menu, seek_in_film};
use crate::number::clock;
use crate::parts::{Button, Look as _, icon, readable, ring, sentence, words};
use crate::theme;

const PICTURE: f32 = 20.0;

/// What stands for a message's chip: its picture or icon, its name and its time.
pub fn chip(
    id: impl Into<gpui::ElementId>,
    chip: &Chip,
    models: &Models,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let fps = models.transport.read(cx).fps();
    let picture = chip.picture.as_ref().and_then(|(media, at)| {
        let pictures = models.pictures.clone();
        pictures.update(cx, |pictures, cx| pictures.frame(media, *at, 40, cx))
    });
    let mark = match picture {
        Some(picture) => crate::parts::thumbnail(picture, PICTURE * 1.5, PICTURE),
        None => icon(chip_icon(&chip.kind), 13.0, theme::TEXT_2).into_any_element(),
    };
    let shows_time = !matches!(
        chip.kind,
        ChipKind::Moment | ChipKind::Range(..) | ChipKind::Area(..)
    );
    let time = chip
        .frame
        .filter(|_| shows_time)
        .map(|frame| words(clock(frame / fps), theme::SMALL, theme::TEXT_2).figures());
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(6.0))
        .max_w_full()
        .h(px(24.0))
        .pl(px(if chip.picture.is_some() { 2.0 } else { 7.0 }))
        .pr(px(7.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::ACTIVE)
        .child(mark)
        .child(words(chip.label.clone(), theme::SMALL, theme::TEXT).truncate())
        .children(time)
}

pub fn chip_icon(kind: &ChipKind) -> Icon {
    match kind {
        ChipKind::Media(_) => Icon::Media,
        ChipKind::Item(_) => Icon::Titles,
        ChipKind::Track(_) => Icon::Lanes,
        ChipKind::Effect(..) | ChipKind::Transition(_) => Icon::Effects,
        ChipKind::Marker | ChipKind::Moment | ChipKind::Range(..) => Icon::History,
        ChipKind::File(_) | ChipKind::Image { .. } => Icon::File,
        ChipKind::Skill(_) => Icon::Labs,
        ChipKind::Brief(_) => Icon::Transcript,
        ChipKind::Area(..) => Icon::Area,
        ChipKind::Earlier => Icon::Select,
    }
}

/// Goes to a frame, and selects the item there.
pub fn go_to(models: &Models, frame: Option<f64>, item: Option<&str>, cx: &mut App) {
    if let Some(frame) = frame {
        let board = models.session.read(cx).kept_board();
        let is_here = item.is_some_and(|id| board.is_some_and(|board| board.find(id).is_some()));
        match is_here {
            true => models
                .transport
                .update(cx, |transport, cx| transport.seek(frame, cx)),
            false => seek_in_film(models, frame, cx),
        }
    }
    if let Some(item) = item {
        let id = item.to_string();
        models.session.update(cx, |session, cx| {
            session.select(&id, crate::session::Pick::Only, false, cx)
        });
    }
}

fn open_chip(models: &Models, chip: &Chip, cx: &mut App) {
    let item = match &chip.kind {
        ChipKind::Item(id) => Some(id.as_str()),
        _ => None,
    };
    go_to(models, chip.frame, item, cx);
}

impl Chat {
    pub(super) fn turn(
        &mut self,
        index: usize,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(turn) = self.turns.get(index).cloned() else {
            return div().into_any_element();
        };
        let is_last = index + 1 == self.turns.len();
        let is_running = turn.status == TurnStatus::Running;
        let pieces = self.pieces(&turn, cx);
        let change = turn
            .change
            .as_ref()
            .filter(|_| !is_running)
            .map(|change| self.change(&turn, change, cx));
        let copies = self.copies(&turn, cx);
        let critics = turn.pieces.iter().enumerate().filter_map(|(at, piece)| {
            let Piece::Critic(critic) = piece else {
                return None;
            };
            Some(self.critic(&turn, at, critic, cx))
        });
        let critics: Vec<_> = critics.collect();
        let end = match is_running {
            true => self.now_line(cx),
            false => Some(self.foot(&turn, cx)),
        };
        let failure = match &turn.status {
            TurnStatus::Failed(trouble) => Some(self.trouble("failure", trouble, is_last)),
            _ => None,
        };
        let by_user = self.by_user(&turn, cx);
        div()
            .id(SharedString::from(turn.id.clone()))
            .group("turn")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .px(px(SIDE))
            .pt(px(if index == 0 { 8.0 } else { 20.0 }))
            .when(is_last, |it| it.pb(px(12.0)))
            .children(by_user)
            .children(self.bubble(&turn, cx))
            .children(pieces)
            .children(change)
            .children(copies)
            .children(critics)
            .children(failure)
            .children(end)
            .into_any_element()
    }

    fn bubble(&self, turn: &Turn, cx: &mut Context<Self>) -> Option<AnyElement> {
        if turn.prompt.is_empty() && turn.chips.is_empty() {
            return None;
        }
        let chips: Vec<_> = turn
            .chips
            .iter()
            .enumerate()
            .map(|(index, it)| {
                let models = self.models.clone();
                let own = it.clone();
                let leads_somewhere = it.frame.is_some() || matches!(it.kind, ChipKind::Item(_));
                let shown = chip(index, it, &self.models, cx).aria_label(it.label.clone());
                match leads_somewhere {
                    false => shown.role(Role::Label),
                    true => shown
                        .role(Role::Button)
                        .tab_index(0)
                        .cursor_pointer()
                        .hover(|style| style.bg(theme::SEGMENT))
                        .focus_visible(ring)
                        .on_click(move |_: &ClickEvent, _, cx| open_chip(&models, &own, cx)),
                }
            })
            .collect();
        let row = (!chips.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .justify_end()
                .gap(px(4.0))
                .children(chips)
        });
        let text = (!turn.prompt.is_empty()).then(|| {
            readable("prompt", turn.prompt.clone(), theme::CHAT, theme::TEXT)
                .px(px(12.0))
                .py(px(8.0))
                .rounded(px(12.0))
                .bg(theme::BUBBLE)
        });
        let own = div()
            .id("yours")
            .role(Role::Article)
            .aria_label(format!("You: {}", turn.prompt))
            .max_w(relative(0.85))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(4.0))
            .children(row)
            .children(text);
        Some(div().flex().justify_end().child(own).into_any_element())
    }

    fn pieces(&mut self, turn: &Turn, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let mut at = 0;
        while at < turn.pieces.len() {
            match &turn.pieces[at] {
                Piece::Step(_) => {
                    let steps = turn.pieces[at..].iter();
                    let steps = steps.map_while(|piece| match piece {
                        Piece::Step(step) => Some(step),
                        _ => None,
                    });
                    let steps: Vec<&Step> = steps.collect();
                    let count = steps.len();
                    rows.extend(self.log(turn, at, &steps, cx));
                    at += count;
                    continue;
                }
                Piece::Text { text, live } => {
                    let has_words = !*live || !whole_words(text).trim().is_empty();
                    rows.extend(
                        has_words
                            .then(|| self.reply_text(turn, at, *live, cx))
                            .flatten(),
                    );
                }
                Piece::Answered { question, answer } => rows.push(answered(at, question, answer)),
                Piece::Note(note) => rows.push(self.note(turn, at, note)),
                Piece::Critic(_) => {}
            }
            at += 1;
        }
        rows
    }

    fn reply_text(
        &mut self,
        turn: &Turn,
        at: usize,
        is_live: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let state = &self.text(turn, at, cx)?;
        let transport = self.models.transport.clone();
        let text = TextView::new(state)
            .selectable(true)
            .stream_fade(is_live)
            .style(super::log::prose())
            .on_link_click(move |link, _, _, cx| match link.strip_prefix('#') {
                Some(at) => {
                    let Ok(at) = at.parse::<f64>() else { return };
                    transport.update(cx, |transport, cx| {
                        transport.seek(at * transport.fps(), cx);
                    });
                }
                None if link.starts_with("https://") => cx.open_url(link),
                None => {}
            });
        let row = div()
            .id(("reply", at))
            .type_size(theme::CHAT)
            .text_color(theme::TEXT)
            .on_mouse_down(MouseButton::Right, open_text_menu)
            .child(text);
        Some(row.into_any_element())
    }

    /// The edits you made since the turn before. They unfold.
    fn by_user(&self, turn: &Turn, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = match turn.by_user.len() {
            0 => return None,
            1 => "You made 1 edit".to_string(),
            many => format!("You made {many} edits"),
        };
        let id = format!("{}-yours", turn.id);
        let is_open = self.models.talk.read(cx).is_open(&id);
        let lines = is_open.then(|| {
            let session = self.models.session.read(cx);
            let lines = turn.by_user.iter().map(|line| {
                words(session.in_words(line), theme::SMALL, theme::TEXT_3).whitespace_normal()
            });
            let lines: Vec<_> = lines.collect();
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .pb(px(4.0))
                .children(lines)
        });
        let head = self.fold(id, text, theme::SMALL, theme::TEXT_3, cx);
        let block = div()
            .flex()
            .flex_col()
            .items_start()
            .child(head)
            .children(lines);
        Some(block.into_any_element())
    }

    fn note(&self, turn: &Turn, at: usize, note: &Note) -> AnyElement {
        let offer = note.offer.map(|offer| {
            let small = |button: Button| button.size(theme::SMALL).height(theme::DENSE);
            match offer {
                Offer::ShowPlan => {
                    let desk = self.models.desk.clone();
                    small(Button::quiet("show-plan", "Open the plan"))
                        .on_press(move |_, _, cx| desk.update(cx, |it, cx| it.show_plan(true, cx)))
                }
                Offer::BringBack => {
                    let (talk, turn) = (self.models.talk.clone(), turn.id.clone());
                    small(Button::quiet("bring-back", "Bring back")).on_press(move |_, _, cx| {
                        let turn = turn.clone();
                        talk.read(cx).order(Order::BringBack { turn });
                    })
                }
            }
        });
        div()
            .id(("note", at))
            .role(Role::Note)
            .aria_label(note.text.clone())
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(
                words(note.text.clone(), theme::BODY, theme::TEXT_3)
                    .whitespace_normal()
                    .min_w_0(),
            )
            .children(offer)
            .into_any_element()
    }

    /// The one line that says what is happening.
    fn now_line(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let talk = self.models.talk.read(cx);
        let agent = talk.agent()?;
        let is_waiting = !agent.requests.is_empty();
        let doing = match (&agent.now, is_waiting) {
            (_, true) => "Waiting for you".to_string(),
            (Some(now), false) => {
                let took = now.since.elapsed();
                match took >= LONG_STEP {
                    true => format!("{}, {} s", now.doing, took.as_secs()),
                    false => now.doing.clone(),
                }
            }
            (None, false) => "Thinking".to_string(),
        };
        let line = div()
            .id("now")
            .role(Role::Status)
            .aria_label(doing.clone())
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(24.0))
            .child(dot(theme::agent(talk.place())))
            .child(
                words(doing, theme::BODY, theme::TEXT_2)
                    .figures()
                    .truncate()
                    .min_w_0(),
            );
        Some(line.into_any_element())
    }

    fn foot(&self, turn: &Turn, _: &mut Context<Self>) -> AnyElement {
        let first = match &turn.status {
            TurnStatus::Stopped => "Stopped".to_string(),
            TurnStatus::Failed(_) => "Didn't finish".to_string(),
            _ => turn.model.clone(),
        };
        let took = (turn.seconds >= 1.0).then(|| in_words(turn.seconds));
        let spent = turn.spend;
        let spent = (spent > 0.0).then(|| format!("about ${spent:.2} on your keys"));
        let facts = [Some(first).filter(|it| !it.is_empty()), took, spent];
        let facts = facts.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let reply = turn.pieces.iter().rev().find_map(|piece| match piece {
            Piece::Text { text, .. } => Some(text.clone()),
            _ => None,
        });
        let copy = reply.map(|reply| {
            let button = Button::icon("copy", Icon::Copy, "Copy the reply")
                .icon_size(14.0)
                .height(theme::DENSE)
                .on_press(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(reply.clone()));
                });
            div()
                .opacity(0.0)
                .group_hover("turn", |style| style.opacity(1.0))
                .child(button)
        });
        div()
            .flex()
            .items_center()
            .h(px(24.0))
            .gap(px(4.0))
            .child(sentence(facts, theme::SMALL, theme::TEXT_3).figures())
            .children(copy)
            .into_any_element()
    }
}

fn answered(at: usize, question: &str, answer: &str) -> AnyElement {
    div()
        .id(("answered", at))
        .role(Role::Article)
        .aria_label(format!("{question} {answer}"))
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(readable(
            "question",
            question.to_string(),
            theme::BODY,
            theme::TEXT_3,
        ))
        .child(readable(
            "answer",
            answer.to_string(),
            theme::BODY,
            theme::TEXT_2,
        ))
        .into_any_element()
}

fn in_words(seconds: f64) -> String {
    match seconds.round() {
        took if took < 60.0 => format!("{took} s"),
        took => format!("{} min {} s", (took / 60.0).floor(), took % 60.0),
    }
}

/// The words over a folded log.
pub fn worked_for(steps: &[&Step]) -> String {
    let failed = steps.iter().any(|step| step.status == StepStatus::Failed);
    let times = steps.iter().map(|step| step.seconds);
    let work = match (times.sum::<Option<f64>>(), steps.len()) {
        (Some(took), _) if took < 1.0 => "Worked for a moment".to_string(),
        (Some(took), _) => format!("Worked for {}", in_words(took)),
        (None, 1) => "1 step".to_string(),
        (None, many) => format!("{many} steps"),
    };
    match failed {
        true => format!("{work}, with a step that failed"),
        false => work,
    }
}

pub fn step_time(step: &Step) -> String {
    let long = step.seconds.filter(|time| *time >= 1.0);
    long.map(in_words).unwrap_or_default()
}
