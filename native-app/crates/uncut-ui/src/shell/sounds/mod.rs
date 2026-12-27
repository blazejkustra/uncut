//! The library's Sound: music and effects to find, to hear and to put on the timeline.

mod folders;
mod rows;
mod wave;

use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Entity, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render, Role,
    ScrollStrategy, SharedString, StatefulInteractiveElement as _, Styled as _,
    UniformListScrollHandle, Window, div, prelude::FluentBuilder as _, px, uniform_list,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_core::library::Credits;
use uncut_protocol::{KeyProvider, LibraryKind, LibrarySource};

use crate::assets::Icon;
use crate::desk::{Models, Section};
use crate::parts::{
    Button, Notice, Popups, Scrollbar, Segments, Select, TextField, Toast, nothing, words,
};
use crate::setup::machine;
use crate::shell::key_form::KeyForm;
use crate::sounds::{Goes, Sound, Source};
use crate::theme;

const SIDE: f32 = 16.0;
const KINDS: [(LibraryKind, &str); 2] =
    [(LibraryKind::Music, "Music"), (LibraryKind::Sfx, "Effects")];

/// What a list was made of.
#[derive(PartialEq)]
struct Basis {
    version: u64,
    typed: SharedString,
}

pub struct SoundLibrary {
    models: Models,
    /// What is typed for music and for effects.
    inputs: [Entity<InputState>; 2],
    listed: Option<(Basis, Rc<Vec<Sound>>)>,
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    key: Entity<KeyForm>,
    is_shown: bool,
}

impl SoundLibrary {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.desk, |this, desk, cx| {
            let is_shown = desk.read(cx).section == Section::Sound;
            this.show(is_shown, cx);
        })
        .detach();
        cx.observe(&models.sounds, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.listening, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() && this.is_shown {
                this.models.sounds.update(cx, |sounds, cx| sounds.look(cx));
            }
        })
        .detach();
        cx.observe(&machine(cx), |this, _, cx| {
            if this.is_shown && this.models.sounds.read(cx).needs_key() {
                this.models.sounds.update(cx, |sounds, cx| sounds.look(cx));
            }
        })
        .detach();
        let key = cx.new(|cx| KeyForm::new(KeyProvider::Freesound, window, cx));
        let focus = cx.focus_handle().tab_stop(true);
        cx.on_focus(&focus, window, |this, _, cx| {
            this.chosen = this.chosen.or(Some(0));
            cx.notify();
        })
        .detach();
        let mut input = |cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx));
            cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::Change => {
                    this.chosen = None;
                    this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.search(cx),
                _ => {}
            })
            .detach();
            input
        };
        Self {
            inputs: [input(cx), input(cx)],
            models,
            listed: None,
            chosen: None,
            scroll: UniformListScrollHandle::new(),
            focus,
            key,
            is_shown: false,
        }
    }

    fn show(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        if self.is_shown == is_shown {
            return;
        }
        self.is_shown = is_shown;
        match is_shown {
            true => self.models.sounds.update(cx, |sounds, cx| sounds.look(cx)),
            false => self.models.listening.update(cx, |it, cx| it.stop(cx)),
        }
    }

    fn input(&self, cx: &App) -> &Entity<InputState> {
        let kind = self.models.sounds.read(cx).kind;
        let place = KINDS.iter().position(|(known, _)| *known == kind);
        &self.inputs[place.unwrap_or(0)]
    }

    fn typed(&self, cx: &App) -> SharedString {
        self.input(cx).read(cx).value()
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let typed = self.typed(cx);
        self.chosen = None;
        self.models
            .sounds
            .update(cx, |sounds, cx| sounds.search(&typed, cx));
    }

    /// The sounds to show, listed again only when something they are made of changed.
    fn sounds(&mut self, cx: &App) -> Rc<Vec<Sound>> {
        let sounds = self.models.sounds.read(cx);
        let basis = Basis {
            version: sounds.version,
            typed: self.typed(cx),
        };
        if let Some((made_of, listed)) = &self.listed
            && *made_of == basis
        {
            return listed.clone();
        }
        let listed = Rc::new(sounds.list(&basis.typed));
        self.listed = Some((basis, listed.clone()));
        listed
    }

    /// Music or effects, beside the name of the section.
    pub fn kinds(&self, cx: &App) -> AnyElement {
        let kind = self.models.sounds.read(cx).kind;
        let chosen = KINDS.iter().position(|(known, _)| *known == kind);
        let models = self.models.clone();
        let names = KINDS.map(|(_, name)| (name.into(), SharedString::default()));
        let kinds = Segments::new(
            "sound-kind",
            "Kind of sound",
            names,
            chosen.unwrap_or(0),
            move |index, _, cx| {
                models.listening.update(cx, |it, cx| it.stop(cx));
                models
                    .sounds
                    .update(cx, |sounds, cx| sounds.show_kind(KINDS[index].0, cx));
            },
        );
        div().mr(px(7.0)).child(kinds).into_any_element()
    }

    fn field(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sounds = self.models.sounds.read(cx);
        let what = match sounds.kind {
            LibraryKind::Music => "music",
            LibraryKind::Sfx => "effects",
        };
        let text = match sounds.source() {
            Source::Pack => "Search Uncut's sounds".to_string(),
            Source::Folders => "Search your folders".to_string(),
            Source::MusicApp => "Search your Music library".to_string(),
            online => format!("Search {what} on {}", online.name()),
        };
        let input = self.input(cx).clone();
        input.update(cx, |input, cx| {
            input.set_placeholder(text.clone(), window, cx);
        });
        TextField::new(text, &input).with_icon(Icon::Search)
    }

    fn choices(&self, cx: &App) -> impl IntoElement + use<> {
        let sounds = self.models.sounds.read(cx);
        let sources = sounds.sources();
        let chosen = sources.iter().position(|it| *it == sounds.source());
        let names: Vec<_> = sources.iter().map(|source| source.name()).collect();
        let (models, typed) = (self.models.clone(), self.typed(cx));
        let source = Select::new(
            "sound-source",
            "Where from",
            names,
            chosen,
            move |index, _, cx| {
                models.listening.update(cx, |it, cx| it.stop(cx));
                models.sounds.update(cx, |sounds, cx| {
                    sounds.choose_source(sources[index], &typed, cx);
                });
            },
        );
        let mood = sounds.source().has_moods().then(|| self.mood(cx));
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .child(source)
            .children(mood)
    }

    fn mood(&self, cx: &App) -> Select {
        let sounds = self.models.sounds.read(cx);
        let (name, any) = match sounds.kind {
            LibraryKind::Music => ("Mood", "Any mood"),
            LibraryKind::Sfx => ("Kind of effect", "Any kind"),
        };
        let moods = sounds.moods();
        let chosen = sounds.mood().and_then(|mood| {
            let place = moods.iter().position(|it| it.id == mood.id)?;
            Some(place + 1)
        });
        let names = std::iter::once(any).chain(moods.iter().map(|mood| mood.name));
        let names: Vec<_> = names.collect();
        let (models, typed) = (self.models.clone(), self.typed(cx));
        Select::new(
            "sound-mood",
            name,
            names,
            Some(chosen.unwrap_or(0)),
            move |index, _, cx| {
                let mood = index.checked_sub(1).map(|index| moods[index]);
                models.sounds.update(cx, |sounds, cx| {
                    sounds.choose_mood(mood, &typed, cx);
                });
            },
        )
    }

    fn list(&self, sounds: Rc<Vec<Sound>>, cx: &mut Context<Self>) -> AnyElement {
        let has_more = self
            .models
            .sounds
            .read(cx)
            .found()
            .is_some_and(|found| found.has_more());
        let count = sounds.len();
        let rows = uniform_list(
            "sounds",
            count + usize::from(has_more),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                let row = |index: usize| match sounds.get(index) {
                    Some(sound) => this.row(index, sound, window, cx),
                    None => this.more(cx),
                };
                range.map(row).collect::<Vec<_>>()
            }),
        );
        div()
            .id("sounds")
            .role(Role::ListBox)
            .aria_label("Sounds")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .flex_1()
            .min_h_0()
            .child(rows.track_scroll(&self.scroll).size_full())
            .child(Scrollbar::new(
                "sounds-bar",
                &self.scroll.0.borrow().base_handle,
            ))
            .into_any_element()
    }

    fn more(&self, cx: &App) -> AnyElement {
        let sounds = self.models.sounds.clone();
        let is_busy = sounds.read(cx).is_busy();
        let label = if is_busy {
            "Searching…"
        } else {
            "More results"
        };
        let more = Button::quiet("more-sounds", label)
            .size(theme::SMALL)
            .disabled(is_busy.then_some("The search goes on"))
            .on_press(move |_, _, cx| sounds.update(cx, |sounds, cx| sounds.more(cx)));
        div()
            .h(px(rows::ROW))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .child(more)
            .into_any_element()
    }

    /// Up and down choose, Space plays and Return adds.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let sounds = self.sounds(cx);
        let Some(last) = sounds.len().checked_sub(1) else {
            return;
        };
        let chosen = self.chosen.filter(|chosen| *chosen <= last);
        let next = match (event.keystroke.key.as_str(), chosen) {
            ("down", Some(chosen)) => (chosen + 1).min(last),
            ("up", Some(chosen)) => chosen.saturating_sub(1),
            ("home", _) | ("down" | "up", None) => 0,
            ("end", _) => last,
            ("space", Some(chosen)) => {
                cx.stop_propagation();
                self.toggle(&sounds[chosen].id, false, cx);
                return;
            }
            ("enter", Some(chosen)) => {
                cx.stop_propagation();
                self.add(&sounds[chosen], window, cx);
                return;
            }
            _ => return,
        };
        cx.stop_propagation();
        self.chosen = Some(next);
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn toggle(&self, sound: &str, is_together: bool, cx: &mut Context<Self>) {
        self.models
            .listening
            .update(cx, |it, cx| it.toggle(sound, is_together, cx));
    }

    fn add(&self, sound: &Sound, window: &mut Window, cx: &mut Context<Self>) {
        self.models
            .sounds
            .update(cx, |it, cx| it.add(sound, Goes::ToPlayhead, window, cx));
    }

    /// What stands in place of an empty list.
    fn empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let sounds = self.models.sounds.read(cx);
        if sounds.needs_key() {
            let text = nothing(
                "Freesound needs your key",
                "It is free, and Freesound gives you one for your account.",
            );
            return with_button(text, div().w_full().px(px(SIDE)).child(self.key.clone()));
        }
        if sounds.found().and_then(|found| found.limit()).is_some() || sounds.problem().is_some() {
            return div().flex_1().into_any_element();
        }
        if sounds.is_busy() {
            return nothing("Searching…", "The first sounds come in a moment.").into_any_element();
        }
        let typed = self.typed(cx);
        match sounds.source() {
            Source::Pack => {
                let desk = self.models.desk.clone();
                let make =
                    Button::secondary("make-sound", "Generate one").on_press(move |_, _, cx| {
                        desk.update(cx, |desk, cx| desk.open_section(Section::Generate, cx));
                    });
                with_button(
                    nothing("No sound matches", "Try other words, or generate one."),
                    make,
                )
            }
            Source::Folders | Source::MusicApp => self.no_files(&typed, cx),
            Source::Online(_) => match sounds.found() {
                Some(found) => nothing(
                    format!("Nothing found for \"{}\"", found.words),
                    "Try another word, or add a folder of your own sounds under Your folders.",
                )
                .into_any_element(),
                None => {
                    let what = match sounds.kind {
                        LibraryKind::Music => "Free music",
                        LibraryKind::Sfx => "Free effects",
                    };
                    nothing(what, "Type a word and press Return, or choose a mood.")
                        .into_any_element()
                }
            },
        }
    }

    /// Why there are fewer results, or others, than were asked for.
    fn remarks(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sounds = self.models.sounds.read(cx);
        let found = sounds.found();
        if let Some(problem) = sounds.problem() {
            let again = cx.listener(|this, _, _, cx| this.search(cx));
            let again = Button::secondary("search-again", "Try again").on_press(again);
            return Some(notice(problem.clone(), Some(again)));
        }
        if let Some((sentence, _)) = found.and_then(|found| found.limit()) {
            return Some(notice(sentence, None));
        }
        let instead = found.and_then(|found| found.instead())?;
        Some(remark(instead, theme::TEXT_2).into_any_element())
    }

    /// Where the sounds are from, and the credits of those in the project.
    fn foot(&self, cx: &App) -> Option<AnyElement> {
        let sounds = self.models.sounds.read(cx);
        let notice = match sounds.source() {
            Source::Online(LibrarySource::Openverse) => Some((
                "Made with Openverse, not endorsed by Openverse",
                "https://openverse.org",
            )),
            Source::Online(LibrarySource::Freesound) => {
                Some(("Sounds from Freesound", "https://freesound.org"))
            }
            _ => None,
        };
        let notice = notice.map(|(text, page)| {
            words(text, theme::TINY, theme::TEXT_3)
                .id("sound-notice")
                .role(Role::Link)
                .aria_label(text)
                .cursor_pointer()
                .hover(|style| style.text_color(theme::TEXT_2))
                .on_click(move |_, _, cx| cx.open_url(page))
        });
        let board = self.models.session.read(cx).kept_board();
        let credits = board.map(|board| Credits::of(&board.project));
        let credits = credits.filter(|credits| !credits.is_empty()).map(copy);
        if notice.is_none() && credits.is_none() {
            return None;
        }
        Some(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .gap(px(2.0))
                .px(px(SIDE))
                .py(px(8.0))
                .border_t_1()
                .border_color(theme::HAIRLINE)
                .children(credits)
                .children(notice)
                .into_any_element(),
        )
    }
}

/// Puts the credits of the project on the clipboard, for the description of the video.
fn copy(credits: Credits) -> impl IntoElement {
    let needed = credits.attribution.len();
    let text = match needed {
        0 => "The sounds here need no credit".to_string(),
        1 => "1 sound needs credit".to_string(),
        count => format!("{count} sounds need credit"),
    };
    let button = Button::secondary("copy-credits", "Copy credits")
        .size(theme::SMALL)
        .height(theme::DENSE)
        .on_press(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(credits.to_text()));
            let toast = Toast::new("Credits copied. Paste them in the video's description.");
            Popups::toast(toast, window, cx);
        });
    div()
        .flex()
        .items_center()
        .justify_between()
        .child(words(text, theme::SMALL, theme::TEXT_2))
        .child(button)
}

fn with_button(text: impl IntoElement, button: impl IntoElement) -> AnyElement {
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(12.0))
        .child(div().child(text))
        .child(button)
        .into_any_element()
}

fn notice(text: impl Into<SharedString>, help: Option<Button>) -> AnyElement {
    let notice = Notice::new("sound-problem", text).help(help);
    div()
        .flex_none()
        .px(px(SIDE))
        .pb(px(8.0))
        .child(notice)
        .into_any_element()
}

fn remark(text: impl Into<SharedString>, colour: gpui::Rgba) -> gpui::Stateful<gpui::Div> {
    let text = text.into();
    div()
        .id("sound-remark")
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_none()
        .items_start()
        .justify_between()
        .gap(px(6.0))
        .px(px(SIDE))
        .pb(px(8.0))
        .child(
            words(text, theme::SMALL, colour)
                .whitespace_normal()
                .flex_1()
                .min_w_0(),
        )
}

impl Render for SoundLibrary {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sounds = self.sounds(cx);
        let body = match sounds.is_empty() {
            true => self.empty(cx),
            false => self.list(sounds, cx),
        };
        let (field, remarks) = (self.field(window, cx), self.remarks(cx));
        let folders = self.folders(cx);
        let head = div()
            .flex()
            .flex_none()
            .flex_col()
            .items_start()
            .gap(px(8.0))
            .px(px(SIDE))
            .pb(px(10.0))
            .child(div().w_full().child(field))
            .child(self.choices(cx));
        div()
            .id("sound-library")
            .role(Role::Group)
            .aria_label("Sound library")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(head)
            .children(folders)
            .children(remarks)
            .map(|it| match self.is_shown {
                true => it.child(body),
                false => it,
            })
            .children(self.foot(cx))
    }
}
