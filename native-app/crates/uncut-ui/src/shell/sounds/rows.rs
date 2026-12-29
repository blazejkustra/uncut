//! A sound in the list: play it, drag it or add it.

use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _, px,
};
use uncut_protocol::{LibraryKind, LibraryLicence};

use super::wave::{HEIGHT, wave};
use super::{SIDE, SoundLibrary};
use crate::assets::Icon;
use crate::parts::{Button, notice_line, words};
use crate::sounds::{Heard, Sound, licence_name};
use crate::theme;
use crate::timeline::incoming::{CarriedSound, SoundDrag};

pub const ROW: f32 = 46.0;

impl SoundLibrary {
    pub(super) fn row(
        &self,
        index: usize,
        sound: &Sound,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_chosen = self.chosen == Some(index);
        let is_focused = is_chosen && self.focus.is_focused(window);
        let group = SharedString::from(format!("sound-{index}"));
        let is_adding = self.models.sounds.read(cx).adding.as_ref() == Some(&sound.id);
        let is_on = self.models.listening.read(cx).sound() == Some(sound.id.as_str());
        let shows_tools = is_chosen || is_on || is_adding;
        let tools = div()
            .flex()
            .flex_none()
            .when(!shows_tools, |it| {
                it.invisible()
                    .group_hover(group.clone(), |style| style.visible())
            })
            .children(self.together(index, sound, cx))
            .child(self.plus(index, sound, is_adding, cx));
        let problem = self.models.listening.read(cx).problem(&sound.id);
        let facts = self.facts(sound, cx).into_iter();
        let facts = facts.chain(problem.map(|why| why.to_string()));
        let named: Vec<_> = std::iter::once(sound.title.to_string())
            .chain(facts)
            .collect();
        let row = div()
            .id(SharedString::from(sound.id.clone()))
            .group(group)
            .role(Role::ListBoxOption)
            .aria_label(named.join(", "))
            .aria_selected(is_chosen)
            .size_full()
            .px(px(SIDE - 8.0 - 6.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .rounded(theme::RADIUS_CONTROL)
            .border_1()
            .border_color(match is_focused {
                true => theme::ACCENT,
                false => theme::CLEAR,
            })
            .cursor_pointer()
            .hover(|style| style.bg(theme::HOVER))
            .when(is_chosen, |it| it.bg(theme::HOVER))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose(index, window, cx);
            }))
            .map(|it| self.with_drag(it, sound, cx))
            .child(self.play(index, sound, cx))
            .child(self.text(sound, cx))
            .child(tools);
        div()
            .h(px(ROW))
            .w_full()
            .px(px(8.0))
            .child(row)
            .into_any_element()
    }

    fn choose(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(index);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn with_drag(
        &self,
        row: gpui::Stateful<gpui::Div>,
        sound: &Sound,
        cx: &App,
    ) -> gpui::Stateful<gpui::Div> {
        let Some(board) = self.models.session.read(cx).kept_board() else {
            return row;
        };
        let planned = self.models.sounds.read(cx).planned(sound, &board);
        let drag = SoundDrag {
            sound: Arc::new(sound.clone()),
            planned: Arc::new(planned),
        };
        row.on_drag(drag, |drag, grip, _, cx| {
            let name = drag.sound.title.clone();
            cx.new(|_| CarriedSound { name, grip })
        })
    }

    fn play(&self, index: usize, sound: &Sound, cx: &mut Context<Self>) -> Button {
        let is_on = self.models.listening.read(cx).is_on(&sound.id, false);
        let (icon, name) = match is_on {
            true => (Icon::Stop, "Stop"),
            false => (Icon::Play, "Listen"),
        };
        let id = sound.id.clone();
        Button::icon(
            SharedString::from(format!("play-{id}")),
            icon,
            format!("{name}: {}", sound.title),
        )
        .icon_size(13.0)
        .on(is_on)
        .on_press(cx.listener(move |this, _, window, cx| {
            this.choose(index, window, cx);
            this.toggle(&id, false, cx);
        }))
    }

    fn together(&self, index: usize, sound: &Sound, cx: &mut Context<Self>) -> Option<Button> {
        if self.models.sounds.read(cx).kind == LibraryKind::Music {
            return None;
        }
        let is_on = self.models.listening.read(cx).is_on(&sound.id, true);
        let (icon, name) = match is_on {
            true => (Icon::Stop, "Stop both".to_string()),
            false => (
                Icon::Media,
                format!("Play {} with the timeline, from the playhead", sound.title),
            ),
        };
        let id = sound.id.clone();
        let button = Button::icon(SharedString::from(format!("together-{id}")), icon, name)
            .icon_size(15.0)
            .on(is_on)
            .on_press(cx.listener(move |this, _, window, cx| {
                this.choose(index, window, cx);
                this.toggle(&id, true, cx);
            }));
        Some(button)
    }

    fn plus(&self, index: usize, sound: &Sound, is_adding: bool, cx: &mut Context<Self>) -> Button {
        let sounds = self.models.sounds.read(cx);
        let why_not = match (is_adding, sounds.adding.is_some()) {
            (true, _) => Some("It is copied into the project"),
            (false, true) => Some("Another sound is copied into the project"),
            (false, false) => None,
        };
        let name = match sounds.kind {
            LibraryKind::Music => format!(
                "Add {} at the playhead, as long as the video, with fades",
                sound.title
            ),
            LibraryKind::Sfx => format!("Add {} at the playhead", sound.title),
        };
        let wanted = sound.clone();
        let id = SharedString::from(format!("add-{}", sound.id));
        Button::icon(id, Icon::Plus, name)
            .disabled(why_not)
            .on_press(cx.listener(move |this, _, window, cx| {
                this.choose(index, window, cx);
                this.add(&wanted, window, cx);
            }))
    }

    fn facts(&self, sound: &Sound, cx: &App) -> Vec<String> {
        let mut facts = sound.facts.clone();
        if sound.licence == Some(LibraryLicence::By) {
            let after_length = facts.len().min(2);
            let licence = licence_name(LibraryLicence::By).to_string();
            facts.insert(after_length, licence);
        }
        let board = self.models.session.read(cx).kept_board();
        let is_here =
            board.is_some_and(|board| board.desk().media_from_library(&sound.id).is_some());
        if is_here {
            facts.push("in the project".to_string());
        }
        facts
    }

    /// The title, and under it the facts. While it is heard its wave stands there.
    fn text(&self, sound: &Sound, cx: &App) -> impl IntoElement + use<> {
        let listening = self.models.listening.read(cx);
        let is_adding = self.models.sounds.read(cx).adding.as_ref() == Some(&sound.id);
        let line = |text: String, colour| {
            words(text, theme::SMALL, colour)
                .truncate()
                .into_any_element()
        };
        let outline = listening.outline(&sound.id).or(sound.outline.as_ref());
        let under = match (listening.heard(&sound.id), outline) {
            _ if is_adding => line("Copying into the project…".into(), theme::TEXT_2),
            (Some(Heard::Loading), _) => line("Loading…".into(), theme::TEXT_2),
            (Some(Heard::Part(part)), Some(outline)) => {
                wave(outline.clone(), part).into_any_element()
            }
            _ => match listening.problem(&sound.id) {
                Some(why) => notice_line(why.to_string()).into_any_element(),
                None => line(self.facts(sound, cx).join(", "), theme::TEXT_3),
            },
        };
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(words(sound.title.clone(), theme::BODY, theme::TEXT).truncate())
            .child(div().h(px(HEIGHT)).overflow_hidden().child(under))
    }
}
