//! Every screen and window with a picture of what it shows now.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, Render, RenderImage, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledImage as _, Task, Window, div, img, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_media::capture::{Access, CaptureProblem, Recorder, Right, Source, SourceKind};

use super::OPEN_AGAIN;
use crate::assets::Icon;
use crate::leaving;
use crate::parts::{Button, Popups, Scrollbar, TextField, icon, nothing, ring, sheet, words};
use crate::pictures::picture;
use crate::recording::{Recording, pixels};
use crate::theme;

const WIDTH: f32 = 760.0;
const HEIGHT: f32 = 420.0;
const TILE: (f32, f32) = (224.0, 140.0);
const SHOT: (u32, u32) = (448, 280);
const LOOK_AGAIN: Duration = Duration::from_millis(700);

pub struct Picker {
    recording: Entity<Recording>,
    recorder: Arc<dyn Recorder>,
    search: Entity<InputState>,
    sources: Option<Result<Vec<Source>, CaptureProblem>>,
    /// What macOS says about the screen.
    access: Option<Access>,
    pictures: HashMap<String, Arc<RenderImage>>,
    scroll: ScrollHandle,
    looking: Option<Task<()>>,
    /// For a recording of an agent. It starts with the choice.
    is_for_agent: bool,
}

pub fn open(recording: &Entity<Recording>, window: &mut Window, cx: &mut App) {
    let recording = recording.clone();
    let view = cx.new(|cx| Picker::new(recording, window, cx));
    Popups::open_sheet(view.into(), window, cx);
}

pub fn open_for_agent(recording: &Entity<Recording>, window: &mut Window, cx: &mut App) {
    let recording = recording.clone();
    let view = cx.new(|cx| {
        let mut picker = Picker::new(recording, window, cx);
        picker.is_for_agent = true;
        picker
    });
    Popups::open_sheet(view.into(), window, cx);
}

impl Picker {
    fn new(recording: Entity<Recording>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        cx.on_release(|this, cx| {
            if this.is_for_agent {
                let recording = this.recording.clone();
                recording.update(cx, |recording, cx| recording.nothing_picked(cx));
            }
            for (_, picture) in this.pictures.drain() {
                cx.drop_image(picture, None);
            }
        })
        .detach();
        let recorder = recording.read(cx).recorder();
        let mut picker = Self {
            recording,
            recorder,
            search,
            sources: None,
            access: None,
            pictures: HashMap::new(),
            scroll: ScrollHandle::new(),
            looking: None,
            is_for_agent: false,
        };
        picker.look(cx);
        picker
    }

    /// The list and its pictures stay as they are now while the picker is open.
    fn look(&mut self, cx: &mut Context<Self>) {
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(recorder) = this.read_with(cx, |this, _| this.recorder.clone()) else {
                    return;
                };
                let asked = recorder.clone();
                let found = cx.background_spawn(async move {
                    let access = asked.access(Right::Screen);
                    (access, asked.sources())
                });
                let (access, found) = found.await;
                let ids = found.as_deref().unwrap_or_default().iter();
                let ids: Vec<_> = ids.map(|source| source.id.clone()).collect();
                let listed = this.update(cx, |this, cx| {
                    this.access = Some(access);
                    this.sources = Some(found);
                    cx.notify();
                });
                if listed.is_err() {
                    return;
                }
                for id in ids {
                    let (asked, wanted) = (recorder.clone(), id.clone());
                    let shot = cx.background_spawn(async move {
                        asked.shot(&wanted, SHOT).map(pixels).and_then(picture)
                    });
                    let shot = shot.await;
                    if this.update(cx, |this, cx| this.show(id, shot, cx)).is_err() {
                        return;
                    }
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    fn show(&mut self, id: String, shot: Option<Arc<RenderImage>>, cx: &mut Context<Self>) {
        let Some(shot) = shot else {
            return;
        };
        if let Some(before) = self.pictures.insert(id, shot) {
            cx.drop_image(before, None);
        }
        cx.notify();
    }

    fn choose(&mut self, source: Option<Source>, window: &mut Window, cx: &mut Context<Self>) {
        let is_for_agent = self.is_for_agent;
        let listed = self
            .sources
            .clone()
            .and_then(Result::ok)
            .unwrap_or_default();
        self.recording.update(cx, |recording, cx| match source {
            Some(source) if is_for_agent => {
                recording.note_sources(listed);
                recording.take_for_agent(source, window, cx);
            }
            source => recording.choose_source(source, cx),
        });
        Popups::close_sheet(window, cx);
    }

    fn tile(&self, source: &Source, cx: &mut Context<Self>) -> AnyElement {
        let chosen = &self.recording.read(cx).choice().source;
        let is_chosen = !self.is_for_agent && chosen.as_ref() == Some(&source.id);
        let name: SharedString = source.name.clone().into();
        let app = source.app.clone().filter(|app| *app != source.name);
        let label = match &app {
            Some(app) => format!("{app}, {name}"),
            None => name.to_string(),
        };
        let inside = match self.pictures.get(&source.id) {
            Some(shown) => img(shown.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => icon(Icon::Machines, 20.0, theme::TEXT_3).into_any_element(),
        };
        let source = source.clone();
        div()
            .id(SharedString::from(source.id.clone()))
            .role(Role::RadioButton)
            .aria_label(label)
            .aria_toggled(is_chosen.into())
            .tab_index(0)
            .w(px(TILE.0))
            .p(px(6.0))
            .rounded(theme::RADIUS_BLOCK)
            .cursor_pointer()
            .focus_visible(ring)
            .when(is_chosen, |it| it.bg(theme::ACTIVE))
            .when(!is_chosen, |it| it.hover(|style| style.bg(theme::HOVER)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.choose(Some(source.clone()), window, cx);
            }))
            .child(
                div()
                    .h(px(TILE.1 - 12.0))
                    .rounded(theme::RADIUS_CONTROL)
                    .overflow_hidden()
                    .bg(theme::STAGE)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(inside),
            )
            .child(words(name, theme::BODY, theme::TEXT).mt(px(6.0)).truncate())
            .children(app.map(|app| words(app, theme::SMALL, theme::TEXT_3).truncate()))
            .into_any_element()
    }

    fn group(
        &self,
        name: &'static str,
        sources: &[&Source],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if sources.is_empty() {
            return None;
        }
        let tiles: Vec<_> = sources.iter().map(|source| self.tile(source, cx)).collect();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(words(name, theme::BODY, theme::TEXT_2).font_weight(theme::MEDIUM))
                .child(
                    div()
                        .mx(px(-6.0))
                        .flex()
                        .flex_wrap()
                        .gap(px(8.0))
                        .children(tiles),
                )
                .into_any_element(),
        )
    }

    /// The way to the right without which there is nothing to choose from.
    fn way_to_the_right(&self) -> Option<AnyElement> {
        let recording = self.recording.clone();
        let (title, next, buttons) = match self.access? {
            Access::Allowed => return None,
            Access::Restricted => (
                "This Mac doesn't let apps record the screen",
                "It is managed, and its rules turn that off.",
                Vec::new(),
            ),
            Access::NotAsked => (
                "macOS has to let Uncut record the screen",
                "Your screens and windows are here as soon as it does.",
                vec![
                    Button::primary("ask-macos-here", "Ask macOS for the screen").on_press(
                        move |_, _, cx| {
                            recording.update(cx, |it, cx| it.ask(Right::Screen, cx));
                        },
                    ),
                ],
            ),
            Access::Refused => (
                "macOS doesn't let Uncut record the screen yet",
                "Turn Uncut on in System Settings, under Screen & System Audio Recording. Then \
                 open Uncut again, as macOS often tells it only after that.",
                vec![
                    Button::primary("open-privacy-here", "Allow it in System Settings")
                        .on_press(move |_, _, cx| recording.read(cx).open_settings(Right::Screen)),
                    Button::secondary("open-again-here", OPEN_AGAIN).on_press(|_, window, cx| {
                        Popups::close_sheet(window, cx);
                        leaving::open_again(cx);
                    }),
                ],
            ),
        };
        let buttons = div().flex().justify_center().gap(px(8.0)).children(buttons);
        Some(
            div()
                .size_full()
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(16.0))
                .child(nothing(title, next).h_auto())
                .child(buttons)
                .into_any_element(),
        )
    }

    fn content(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(way) = self.way_to_the_right() {
            return way;
        }
        let sources = match &self.sources {
            None => return words("Looking…", theme::BODY, theme::TEXT_3).into_any_element(),
            Some(Err(problem)) => {
                let next = "Uncut looks again until it finds them.";
                return nothing(problem.to_string(), next).into_any_element();
            }
            Some(Ok(sources)) => sources,
        };
        let wanted = self.search.read(cx).value().trim().to_lowercase();
        let fits = |source: &&Source| {
            let app = source.app.as_deref().unwrap_or_default();
            let all = format!("{app} {}", source.name).to_lowercase();
            wanted.split_whitespace().all(|word| all.contains(word))
        };
        let fitting = sources.iter().filter(fits);
        let (screens, windows): (Vec<_>, Vec<_>) =
            fitting.partition(|source| source.kind == SourceKind::Screen);
        if screens.is_empty() && windows.is_empty() {
            let title = "Nothing has that name";
            return nothing(title, "Search for an app or a title.").into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .children(self.group("Screens", &screens, cx))
            .children(self.group("Windows", &windows, cx))
            .into_any_element()
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = self.content(cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(TextField::new("Search windows", &self.search).with_icon(Icon::Search))
            .child(
                div()
                    .relative()
                    .h(px(HEIGHT))
                    .child(
                        div()
                            .id("sources")
                            .role(Role::RadioGroup)
                            .aria_label("Screens and windows")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(content),
                    )
                    .child(Scrollbar::new("sources-scrollbar", &self.scroll)),
            );
        let has_source = !self.is_for_agent && self.recording.read(cx).choice().source.is_some();
        let none = has_source.then(|| {
            Button::secondary("no-source", "Record no screen")
                .on_press(cx.listener(|this, _, window, cx| this.choose(None, window, cx)))
                .into_any_element()
        });
        let cancel = Button::secondary("leave-sources", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx))
            .into_any_element();
        let buttons = none.into_iter().chain([cancel]).collect();
        sheet("What to record", WIDTH, body, buttons)
    }
}
