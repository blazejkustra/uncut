//! Where an item lies among the others and against the picture, and its keys.

use std::rc::Rc;

use gpui::{AnyElement, App, IntoElement as _, ParentElement as _, Styled as _, div, px};
use uncut_core::plan::{LayerStep, key_ease};
use uncut_model::{Id, ItemType};

use super::rows::{Items, row};
use super::section::Section;
use crate::assets::Icon;
use crate::commands::run;
use crate::keymap::Command;
use crate::menus::open_sequence;
use crate::parts::{Button, Entry, Item, Popups};
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::curves::{Curve, ease_name, eases};
use crate::timeline::plan::{self, Side, align_in_picture, for_all, keys_of, move_layer};
use crate::values::{Keep, apply, local_frame};
use uncut_core::keys::KeyProperty;

/// The move to the next key is the same for every value of a key.
const ANY: Curve = Curve::Key(KeyProperty::X);

fn face(side: Side) -> (&'static str, Icon, &'static str) {
    match side {
        Side::Left => ("to-left", Icon::AtLeft, "To the left edge"),
        Side::Centre => ("to-centre", Icon::AtCenter, "To the centre"),
        Side::Right => ("to-right", Icon::AtRight, "To the right edge"),
        Side::Top => ("to-top", Icon::AtTop, "To the top edge"),
        Side::Middle => ("to-middle", Icon::AtMiddle, "To the middle"),
        Side::Bottom => ("to-bottom", Icon::AtBottom, "To the bottom edge"),
    }
}

impl Items<'_> {
    /// Against the edges and the middle of the picture.
    pub fn alignment(&self) -> AnyElement {
        let buttons = Side::ALL.map(|side| {
            let (id, icon, name) = face(side);
            let (models, ids) = (self.models.clone(), self.ids.clone());
            Button::icon(id, icon, name)
                .height(theme::DENSE)
                .icon_size(14.0)
                .disabled(self.locked.clone())
                .on_press(move |_, window, cx| {
                    let planned = |board: &Board, frame: f64| {
                        for_all(board, &ids, |board, id| {
                            align_in_picture(board, id, side, frame)
                        })
                    };
                    apply(&models, Keep::Edit, planned, window, cx);
                })
        });
        row("Align", div().flex().children(buttons))
    }

    /// Over and under what overlaps it. One item at a time, as two could swap for ever.
    pub fn layer(&self) -> Option<AnyElement> {
        if self.ids.len() != 1 {
            return None;
        }
        let button = |id: &'static str, icon, name: &'static str, step: LayerStep| {
            let why = move_layer(self.board, self.lead.id(), step).err();
            let edit = self.edit(move |board, id| move_layer(board, id, step));
            Button::icon(id, icon, name)
                .height(theme::DENSE)
                .icon_size(14.0)
                .disabled(self.locked.clone().or(why))
                .on_press(move |_, window, cx| edit(window, cx))
        };
        let buttons = div()
            .flex()
            .child(button(
                "forward",
                Icon::Send,
                "Bring forward",
                LayerStep::Forward,
            ))
            .child(button(
                "backward",
                Icon::ArrowDown,
                "Send backward",
                LayerStep::Backward,
            ));
        Some(row("Layer", buttons))
    }

    /// The way from key to key, and how the one at the playhead moves on to the next.
    pub fn keys(&self, cx: &App) -> Option<AnyElement> {
        let is_keyed = self.ids.len() == 1 && !keys_of(self.item()).is_empty();
        if !is_keyed {
            return None;
        }
        let go = |id: &'static str, icon, name: &'static str, command: Command| {
            let models = self.models.clone();
            Button::icon(id, icon, name)
                .height(theme::DENSE)
                .icon_size(14.0)
                .on_press(move |_, window, cx| run(command, &models, window, cx))
        };
        let frame = self.models.transport.read(cx).frame();
        let local = local_frame(self.lead, frame);
        let here = key_ease(self.item(), local).filter(|_| self.lead.holds(frame));
        let choices = eases(ANY).iter().map(|(ease, name)| {
            let (ease, name) = (*ease, *name);
            let edit = self.edit(move |board, id| {
                board
                    .desk()
                    .set_key_ease(id, local, ease)
                    .map(plan::Plan::from)
            });
            (name, Rc::new(edit))
        });
        let choices: Vec<_> = choices.collect();
        let shown = here.map_or("No key here", |ease| ease_name(ANY, ease));
        let ease = Button::quiet("key-ease", shown)
            .named("Ease to the next key")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .chevron()
            .disabled(self.locked.clone().or_else(|| {
                let away = "Move the playhead onto a key first";
                here.is_none().then(|| away.to_string())
            }))
            .on_press(move |press, window, cx| {
                let entries = choices.iter().map(|(name, edit)| {
                    let edit = edit.clone();
                    let item = Item::new(*name, move |window, cx| edit(window, cx));
                    Entry::from(item.checked(*name == shown))
                });
                Popups::menu_under_right(press, entries.collect(), window, cx);
            });
        let controls = div()
            .flex()
            .items_center()
            .child(ease)
            .child(go(
                "previous-key",
                Icon::ChevronLeft,
                "Previous key",
                Command::PreviousKey,
            ))
            .child(go(
                "next-key",
                Icon::ChevronRight,
                "Next key",
                Command::NextKey,
            ));
        Some(row("Keys", controls))
    }

    /// What a clip that is longer than its media does then.
    pub fn at_its_end(&self) -> Vec<AnyElement> {
        let is_clip = self.item().item_type == ItemType::Clip && self.lead.is_timed();
        if !is_clip {
            return Vec::new();
        }
        vec![
            self.switch(
                "Loop",
                |clip| clip.item.loops == Some(true),
                |board, id, on| board.desk().set_loop(id, on).map(plan::Plan::from),
            ),
            self.switch(
                "Hold the last frame",
                |clip| clip.item.hold == Some(true),
                |board, id, on| board.desk().set_hold(id, on).map(plan::Plan::from),
            ),
        ]
    }

    /// What a sequence has to set is in it.
    pub fn sequence(&self) -> Section {
        let models = self.models.clone();
        let one = <&[Id; 1]>::try_from(&self.ids[..]);
        let id = one.map(|[id]| id.clone());
        let why = id.is_err().then_some("Select one sequence to open it");
        let button = Button::secondary("open-sequence", "Open")
            .disabled(why)
            .on_press(move |_, _, cx| {
                if let Ok(id) = &id {
                    open_sequence(&models, id, cx);
                }
            });
        Section::new(
            "Sequence",
            vec![div().flex().child(button).into_any_element()],
        )
    }

    /// As long as the picture it lies over.
    pub fn fit_to_video(&self) -> Option<AnyElement> {
        let [id] = &self.ids[..] else { return None };
        let why = plan::fit_to_video(self.board, id).err();
        let edit = self.edit(plan::fit_to_video);
        let button = Button::secondary("fit-to-video", "Fit to video")
            .disabled(self.locked.clone().or(why))
            .on_press(move |_, window, cx| edit(window, cx));
        Some(div().flex().py(px(4.0)).child(button).into_any_element())
    }
}
