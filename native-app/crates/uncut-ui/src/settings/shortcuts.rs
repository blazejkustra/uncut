//! The keys of the editor, and how they are changed: press one, then press the new key.

use gpui::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, div, px,
};

use super::Settings;
use super::rows::{Group, Row, free, row, strip};
use crate::assets::Icon;
use crate::keymap::{Check, Choice, Command, FIXED, Fixed, Group as Kind, Preset, Settle, key_of};
use crate::parts::{Button, Look as _, Select, icon, words};
use crate::preferences::{prefer, preferences};
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    command: Command,
    /// The key it takes the place of. None is one more.
    slot: Option<usize>,
}

#[derive(Default)]
pub struct Keys {
    listening: Option<(Place, Subscription)>,
    /// A key that ran into something.
    clash: Option<(Place, String, Check)>,
    /// A preset that would drop the user's own keys.
    wanted: Option<Preset>,
}

const KEY: f32 = 22.0;

fn cap(key: impl Into<SharedString>) -> gpui::Div {
    words(key, theme::SMALL, theme::TEXT_2)
        .figures()
        .flex()
        .items_center()
        .justify_center()
        .h(px(KEY))
        .min_w(px(KEY))
        .px(px(6.0))
        .rounded(theme::RADIUS_CLIP)
        .bg(theme::RAISED)
}

fn fixed(kind: Kind) -> impl Iterator<Item = Row> {
    let of_kind = FIXED.iter().filter(move |(it, ..)| *it == kind);
    of_kind.map(move |(_, does, keys, why)| {
        let why = match why {
            Fixed::Menu => "Belongs to the menu bar",
            Fixed::Pointer => "Mouse or trackpad",
            Fixed::Place(place) => place,
        };
        let caps = keys.iter().map(|key| cap(*key).bg(theme::CLEAR));
        let shown = div()
            .id(SharedString::from(format!("{does}, fixed")))
            .role(Role::Label)
            .aria_label(format!("{does}, {}, {why}", keys.join(" or ")))
            .flex()
            .items_center()
            .gap(px(4.0))
            .children(caps)
            .child(icon(Icon::Lock, 12.0, theme::DISABLED));
        let view = line(does, shown.into_any_element());
        free(*does, format!("{} {}", kind.name(), keys.join(" ")), view)
    })
}

fn line(does: &'static str, keys: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .min_h(px(32.0))
        .child(
            words(does, theme::BODY, theme::TEXT)
                .flex_1()
                .min_w_0()
                .truncate(),
        )
        .child(keys)
        .into_any_element()
}

impl Settings {
    pub(super) fn stop_listening(&mut self, cx: &mut Context<Self>) {
        if self.keys.listening.take().is_some() {
            cx.notify();
        }
    }

    /// The next key belongs to the command, whatever else it does.
    fn listen(&mut self, place: Place, window: &gpui::Window, cx: &mut Context<Self>) {
        self.keys.clash = None;
        let (this, here) = (cx.weak_entity(), window.window_handle());
        let host = self.host.clone();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() != here {
                return;
            }
            cx.stop_propagation();
            let key = key_of(&event.keystroke, host.key_code(), window);
            this.update(cx, |this, cx| this.heard(place, &key, cx)).ok();
        });
        self.keys.listening = Some((place, keys));
        cx.notify();
    }

    fn heard(&mut self, place: Place, key: &str, cx: &mut Context<Self>) {
        self.keys.listening = None;
        cx.notify();
        if key == "Esc" {
            return;
        }
        match preferences(cx).keymap.check(place.command, key) {
            Check::Free => self.assign(place, key, Settle::Replace, cx),
            Check::Same => {}
            check => self.keys.clash = Some((place, key.to_string(), check)),
        }
    }

    fn assign(&mut self, place: Place, key: &str, settle: Settle, cx: &mut Context<Self>) {
        self.keys.clash = None;
        prefer(cx, |it| {
            it.keymap.assign(place.command, key, place.slot, settle);
        });
        cx.notify();
    }

    fn choose_preset(&mut self, preset: Preset, cx: &mut Context<Self>) {
        self.keys = Keys::default();
        let now = &preferences(cx).keymap;
        if now.changes.is_empty() {
            prefer(cx, |it| it.keymap = Choice::of(preset));
        } else {
            self.keys.wanted = Some(preset);
        }
        cx.notify();
    }

    fn preset(&self, cx: &Context<Self>) -> Group {
        let now = &preferences(cx).keymap;
        let at = Preset::ALL.iter().position(|it| *it == now.preset);
        let names = Preset::ALL.map(Preset::name);
        let view = cx.entity();
        let select = Select::new("preset", "Preset", names, at, move |index, _, cx| {
            view.update(cx, |this, cx| this.choose_preset(Preset::ALL[index], cx));
        });
        let count = now.changes.len();
        let changed = match count {
            0 => "Every command has the keys of the preset.".to_string(),
            1 => "One command has keys of your own.".to_string(),
            count => format!("{count} commands have keys of your own."),
        };
        let preset = now.preset;
        let reset = Button::quiet("reset-keys", "Reset all")
            .colour(theme::TEXT_2)
            .on_press(cx.listener(move |this, _, _, cx| {
                this.keys = Keys::default();
                this.keys.wanted = Some(preset);
                cx.notify();
            }));
        let controls = div()
            .flex()
            .gap(px(8.0))
            .children((count > 0).then_some(reset))
            .child(select);
        let mut rows = vec![row("Preset", changed, controls)];
        if let Some(wanted) = self.keys.wanted {
            let yes = Button::secondary("use-preset", "Use these keys").on_press(cx.listener(
                move |this, _, _, cx| {
                    this.keys = Keys::default();
                    prefer(cx, |it| it.keymap = Choice::of(wanted));
                    cx.notify();
                },
            ));
            let text = format!("The keys of {} replace your own.", wanted.name());
            let answers = vec![yes.into_any_element(), self.never_mind(cx)];
            rows.push(free("Preset", "", strip("preset-asks", text, answers)));
        }
        Group::untitled(rows)
    }

    fn never_mind(&self, cx: &Context<Self>) -> AnyElement {
        Button::quiet("never-mind", "Cancel")
            .on_press(cx.listener(|this, _, _, cx| {
                this.keys = Keys::default();
                cx.notify();
            }))
            .into_any_element()
    }

    fn waiting(&self, place: Place, cx: &Context<Self>) -> AnyElement {
        let name = format!("Press a key for {}", place.command.does().to_lowercase());
        let waits = cap("Press a key")
            .id("listening")
            .role(Role::Status)
            .aria_label(name)
            .text_color(theme::TEXT)
            .border_1()
            .border_color(theme::ACCENT);
        let remove = place.slot.map(|slot| {
            Button::quiet("remove-key", "Remove")
                .size(theme::SMALL)
                .height(theme::DENSE)
                .on_press(cx.listener(move |this, _, _, cx| {
                    this.keys = Keys::default();
                    prefer(cx, |it| it.keymap.remove(place.command, slot));
                    cx.notify();
                }))
        });
        div()
            .flex()
            .gap(px(4.0))
            .child(waits)
            .children(remove)
            .into_any_element()
    }

    fn caps(&self, command: Command, cx: &Context<Self>) -> AnyElement {
        let choice = &preferences(cx).keymap;
        let does = command.does().to_lowercase();
        let place = |slot| Place { command, slot };
        let listens = |slot| {
            let listening = self.keys.listening.as_ref();
            listening.is_some_and(|(it, _)| *it == place(slot))
        };
        let starts = |slot| {
            let place = place(slot);
            cx.listener(move |this, _: &crate::parts::Press, window, cx| {
                this.listen(place, window, cx);
            })
        };
        let id = |what: &str| SharedString::from(format!("{command:?} {what}"));
        let keys = choice.keys(command);
        let caps = keys.iter().enumerate().map(|(slot, key)| {
            if listens(Some(slot)) {
                return self.waiting(place(Some(slot)), cx);
            }
            Button::quiet(id(key), key.clone())
                .named(format!("{key}, change the key for {does}"))
                .size(theme::SMALL)
                .colour(theme::TEXT)
                .height(KEY)
                .padding(6.0)
                .filled()
                .on_press(starts(Some(slot)))
                .into_any_element()
        });
        let caps: Vec<AnyElement> = caps.collect();
        let more = match listens(None) {
            true => self.waiting(place(None), cx),
            false => Button::icon(id("more"), Icon::Plus, format!("Add a key for {does}"))
                .height(theme::DENSE)
                .icon_size(12.0)
                .icon_colour(theme::TEXT_3)
                .on_press(starts(None))
                .into_any_element(),
        };
        let usual = choice.preset.keys(command);
        let usual = match usual.is_empty() {
            true => "no key".to_string(),
            false => usual.join(" or "),
        };
        let reset = choice.is_changed(command).then(|| {
            Button::icon(
                id("reset"),
                Icon::Reset,
                format!("Back to {usual} for {does}"),
            )
            .height(theme::DENSE)
            .icon_size(12.0)
            .on_press(cx.listener(move |this, _, _, cx| {
                this.keys = Keys::default();
                prefer(cx, |it| drop(it.keymap.changes.remove(&command)));
                cx.notify();
            }))
        });
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .children(reset)
            .children(caps)
            .child(more)
            .into_any_element()
    }

    /// What a key ran into, with the ways out.
    fn clash(&self, command: Command, cx: &Context<Self>) -> Option<AnyElement> {
        let (place, key, check) = self.keys.clash.as_ref()?;
        if place.command != command {
            return None;
        }
        let place = *place;
        let settles = |id: &'static str, name: &'static str, settle: Settle| {
            let key = key.clone();
            Button::secondary(id, name)
                .on_press(cx.listener(move |this, _, _, cx| this.assign(place, &key, settle, cx)))
                .into_any_element()
        };
        let (text, mut answers) = match check {
            Check::Taken(by) => {
                let text = format!("{key} is the key for {}.", by.does().to_lowercase());
                let swap = place
                    .slot
                    .map(|_| settles("swap-key", "Swap", Settle::Swap));
                let replace = settles("replace-key", "Replace", Settle::Replace);
                (text, swap.into_iter().chain([replace]).collect())
            }
            Check::Reserved(by) => (
                format!("{key} stays with the menu: {}.", by.to_lowercase()),
                Vec::new(),
            ),
            Check::Free | Check::Same => return None,
        };
        answers.push(self.never_mind(cx));
        Some(strip("clash", text, answers))
    }

    pub(super) fn shortcuts(&self, cx: &Context<Self>) -> Vec<Group> {
        let commands = |kind: Kind| {
            let commands = Command::ALL.iter().filter(move |it| it.group() == kind);
            commands.map(move |command| {
                let keys = preferences(cx).keymap.keys(*command).join(" ");
                let view = div()
                    .child(line(command.does(), self.caps(*command, cx)))
                    .children(self.clash(*command, cx));
                let words = format!("{} {keys}", kind.name());
                free(command.does(), words, view.into_any_element())
            })
        };
        let groups = Kind::ALL.map(|kind| {
            let rows = commands(kind).chain(fixed(kind)).collect();
            Group::new(kind.name(), rows)
        });
        [self.preset(cx)].into_iter().chain(groups).collect()
    }

    #[cfg(feature = "driver")]
    pub fn listens(&self) -> bool {
        self.keys.listening.is_some()
    }
}
