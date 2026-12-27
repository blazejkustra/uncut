//! The transition into a clip: its kind, which way it goes and how long it is.

use gpui::{App, ParentElement as _, Styled as _, Window, div};
use uncut_model::Item;

use super::rows::{Items, row};
use super::section::Section;
use crate::parts::Button;
use crate::preferences::preferences;
use crate::shell::chat::transition_chip;
use crate::timeline::board::Board;
use crate::timeline::cuts::{put_on_cut, put_transition};
use crate::timeline::plan::{for_all, set_transition};
use crate::values::{Value, transition_cut};

struct Kind {
    name: &'static str,
    /// What tells its modules apart.
    turn: &'static str,
    /// The first is the one it starts with.
    ways: &'static [(&'static str, &'static str)],
}

const fn single(name: &'static str, way: &'static [(&'static str, &'static str)]) -> Kind {
    Kind {
        name,
        turn: "",
        ways: way,
    }
}

static KINDS: [Kind; 16] = [
    single("Crossfade", &[("", "transition.crossfade")]),
    Kind {
        name: "Dip",
        turn: "Colour",
        ways: &[
            ("Black", "transition.dip-to-black"),
            ("White", "transition.dip-to-white"),
        ],
    },
    single("Flash", &[("", "transition.flash")]),
    single("Blur", &[("", "transition.blur")]),
    Kind {
        name: "Zoom",
        turn: "Direction",
        ways: &[("In", "transition.zoom"), ("Out", "transition.zoom-out")],
    },
    Kind {
        name: "Wipe",
        turn: "Direction",
        ways: &[
            ("Right", "transition.wipe"),
            ("Left", "transition.wipe-left"),
            ("Up", "transition.wipe-up"),
            ("Down", "transition.wipe-down"),
        ],
    },
    Kind {
        name: "Push",
        turn: "Direction",
        ways: &[
            ("Left", "transition.push-left"),
            ("Right", "transition.push-right"),
            ("Up", "transition.push-up"),
            ("Down", "transition.push-down"),
        ],
    },
    Kind {
        name: "Slide",
        turn: "Direction",
        ways: &[
            ("Left", "transition.slide-left"),
            ("Right", "transition.slide-right"),
            ("Up", "transition.slide-up"),
            ("Down", "transition.slide-down"),
        ],
    },
    single("Iris", &[("", "transition.iris")]),
    single("Circle", &[("", "transition.circle-close")]),
    single("Clock", &[("", "transition.clock")]),
    Kind {
        name: "Split",
        turn: "Direction",
        ways: &[
            ("Sideways", "transition.split"),
            ("Up and down", "transition.split-horizontal"),
        ],
    },
    single("Box", &[("", "transition.box")]),
    single("Diamond", &[("", "transition.diamond")]),
    single("Diagonal", &[("", "transition.diagonal")]),
    single("Blinds", &[("", "transition.blinds")]),
];

/// The kind and the way of a transition, by their places.
fn known(item: &Item) -> Option<(usize, usize)> {
    let module = &item.transition_in.as_ref()?.module;
    KINDS.iter().enumerate().find_map(|(at, kind)| {
        let way = kind.ways.iter().position(|(_, it)| it == module)?;
        Some((at, way))
    })
}

impl Items<'_> {
    /// Puts a transition on the cut of every item.
    fn puts(&self, seconds: Option<f64>) -> impl Fn(&'static str, &mut Window, &mut App) + 'static {
        let (session, ids) = (self.models.session.clone(), self.ids.clone());
        move |module, window, cx| {
            session.update(cx, |session, cx| match ids.as_slice() {
                [id] => put_on_cut(session, (id, module), seconds, window, cx),
                _ => {
                    if let Some(board) = session.kept_board() {
                        let put =
                            |board: &Board, id: &str| put_transition(board, id, module, seconds);
                        session.edit(for_all(&board, &ids, put), window, cx);
                    }
                }
            });
        }
    }

    pub fn transition(&self, cx: &App) -> Option<Section> {
        transition_cut(self.board, self.lead)?;
        let usual = preferences(cx).transition_seconds;
        let names = std::iter::once("None").chain(KINDS.iter().map(|kind| kind.name));
        let (take_off, put) = (
            self.edit(|board, id| set_transition(board, id, None)),
            self.puts(usual),
        );
        let kinds = self.choice_of(
            "Type".into(),
            names,
            |clip| match clip.item.transition_in {
                None => Some(0),
                Some(_) => known(&clip.item).map(|(kind, _)| kind + 1),
            },
            move |index, window, cx| match index.checked_sub(1) {
                None => take_off(window, cx),
                Some(index) => put(KINDS[index].ways[0].1, window, cx),
            },
        );
        let mut rows = vec![row("Type", kinds)];
        if let Some((kind, _)) = known(self.item()).filter(|(at, _)| KINDS[*at].ways.len() > 1) {
            let (Kind { turn, ways, .. }, put) = (&KINDS[kind], self.puts(usual));
            let ways = self.choice_of(
                (*turn).into(),
                ways.iter().map(|(name, _)| *name),
                move |clip| known(&clip.item).filter(|at| at.0 == kind).map(|at| at.1),
                move |way, window, cx| put(KINDS[kind].ways[way].1, window, cx),
            );
            rows.push(row(*turn, ways));
        }
        if self.item().transition_in.is_none() {
            return Some(Section::new("Transition", rows));
        }
        rows.push(self.value(Value::TransitionLength, cx));
        let remove = self.edit(|board, id| set_transition(board, id, None));
        let button = Button::quiet("remove-transition", "Remove")
            .named("Remove the transition")
            .disabled(self.locked.clone())
            .on_press(move |_, window, cx| remove(window, cx));
        let clips = self.ids.iter().filter_map(|id| self.board.clip(id));
        let chips = clips.filter_map(|clip| transition_chip(clip, self.board.fps));
        let ends = div()
            .flex()
            .items_center()
            .child(self.to_chat(
                "transition to chat".into(),
                "the transition",
                chips.collect(),
            ))
            .child(button);
        Some(Section::new("Transition", rows).beside(ends))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uncut_core::plan::TRANSITIONS;

    use super::*;

    #[test]
    fn every_transition_can_be_chosen() {
        let ways = KINDS.iter().flat_map(|kind| kind.ways);
        let offered: BTreeSet<&str> = ways.map(|(_, module)| *module).collect();
        let all: BTreeSet<&str> = TRANSITIONS.iter().map(|info| info.module).collect();
        assert_eq!(offered, all);
    }
}
