//! The library's Effects: transitions for the cuts, and looks, effects and shaders for the clips.

mod of_plugins;
mod samples;
mod tile;

use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_core::plan::TRANSITIONS;

use self::of_plugins::OfPlugins;
use self::samples::{Base, STEPS, Samples, chosen_clips, luts_of};
use crate::assets::Icon;
use crate::desk::{Models, Section};
use crate::parts::{Button, Scrollbar, Select, TextField, words};
use crate::preferences::{TRANSITION_SECONDS, on_preferences, prefer, preferences};
use crate::setup::machine;
use crate::shell::library::choose_files;
use crate::theme;
use crate::timeline::applied::Applied;
use crate::timeline::board::{Board, Clip};
use crate::values::effects::{EFFECTS, LOOKS};
use crate::values::shaders::SHADERS;

const SIDE: f32 = 16.0;
const GAP: f32 = 8.0;
/// Between two frames of a tile that plays.
const STEP: Duration = Duration::from_millis(90);

#[derive(Clone, Copy, PartialEq)]
enum Group {
    Transitions,
    Looks,
    Effects,
    Shaders,
}

impl Group {
    const ALL: [Self; 4] = [Self::Transitions, Self::Looks, Self::Effects, Self::Shaders];

    fn name(self) -> &'static str {
        match self {
            Self::Transitions => "Transitions",
            Self::Looks => "Looks",
            Self::Effects => "Effects",
            Self::Shaders => "Shaders",
        }
    }

    fn all(self) -> Vec<Applied> {
        match self {
            Self::Transitions => {
                let all = TRANSITIONS.iter();
                all.map(|info| Applied::Transition(info.module)).collect()
            }
            Self::Looks => LOOKS.iter().map(|(id, _)| Applied::Look(id)).collect(),
            Self::Effects => EFFECTS.iter().map(Applied::Effect).collect(),
            Self::Shaders => SHADERS.iter().map(Applied::Shader).collect(),
        }
    }
}

/// A tile that plays, and which of its frames shows.
struct Playing {
    tile: usize,
    step: usize,
    _clock: Task<()>,
}

pub struct EffectLibrary {
    models: Models,
    input: Entity<InputState>,
    samples: Entity<Samples>,
    /// Every tile with its group. Their places are what the pictures are kept by.
    tiles: Vec<(Group, Applied)>,
    of_plugins: OfPlugins,
    only: Option<Group>,
    playing: Option<Playing>,
    width: f32,
    scroll: ScrollHandle,
}

impl EffectLibrary {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let artwork = models.pictures.read(cx).artwork();
        let samples = cx.new(|_| Samples::new(artwork));
        cx.observe(&samples, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.transport, |this, transport, cx| {
            let is_shown = this.models.desk.read(cx).section == Section::Effects;
            if is_shown && !transport.read(cx).is_playing() {
                cx.notify();
            }
        })
        .detach();
        on_preferences(cx, |_, cx| cx.notify());
        cx.observe(&machine(cx), |this, _, cx| this.read_plugins_again(cx))
            .detach();
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search effects"));
        cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.scroll.set_offset(gpui::Point::default());
                cx.notify();
            }
        })
        .detach();
        let of_group = |group: Group| group.all().into_iter().map(move |it| (group, it));
        Self {
            models,
            input,
            samples,
            tiles: Group::ALL.into_iter().flat_map(of_group).collect(),
            of_plugins: OfPlugins::default(),
            only: None,
            playing: None,
            width: 0.0,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            cx.notify();
        }
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self, cx: &App) -> bool {
        self.samples.read(cx).is_waiting() || self.of_plugins.is_reading()
    }

    /// Which group shows, beside the name of the section.
    pub fn groups(this: &Entity<Self>, cx: &App) -> AnyElement {
        let only = this.read(cx).only;
        let chosen = Group::ALL.iter().position(|group| Some(*group) == only);
        let names = std::iter::once("All effects").chain(Group::ALL.map(Group::name));
        let this = this.clone();
        let select = Select::new(
            "effect-group",
            "Section",
            names,
            Some(chosen.map_or(0, |index| index + 1)),
            move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.only = index.checked_sub(1).map(|index| Group::ALL[index]);
                    this.scroll.set_offset(gpui::Point::default());
                    cx.notify();
                });
            },
        );
        div().mr(px(7.0)).child(select).into_any_element()
    }

    fn typed(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_lowercase()
    }

    /// The samples show what a click would change.
    fn follow(&self, board: &Board, cx: &mut Context<Self>) {
        let session = self.models.session.read(cx);
        let playhead = self.models.transport.read(cx).frame();
        let clips = chosen_clips(board, &session.selected, playhead);
        let mut all = board.clips().map(|(_, clip)| clip);
        let clip = clips.first().copied();
        let clip = clip.or_else(|| all.find(|clip| samples::is_drawable(&clip.item)));
        let chosen = session.cut.as_ref();
        let desk = board.desk();
        let cut = match chosen {
            Some(id) => desk.cuts().into_iter().find(|cut| cut.item == *id),
            None => desk.nearest_cut(playhead),
        };
        let cut = cut.and_then(|cut| Some((board.clip(&cut.previous)?, board.clip(&cut.item)?)));
        let base = Base::new(board, clip, cut);
        self.samples
            .update(cx, |samples, cx| samples.follow(base, cx));
    }

    fn play(&mut self, tile: usize, cx: &mut Context<Self>) {
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(STEP).await;
                if this.update(cx, Self::step).is_err() {
                    return;
                }
            }
        });
        self.playing = Some(Playing {
            tile,
            step: 1,
            _clock: clock,
        });
        cx.notify();
    }

    fn step(&mut self, cx: &mut Context<Self>) {
        if let Some(playing) = &mut self.playing {
            playing.step = playing.step % (STEPS - 1) + 1;
            cx.notify();
        }
    }

    fn stop(&mut self, tile: usize, cx: &mut Context<Self>) {
        if self.playing.as_ref().is_some_and(|it| it.tile == tile) {
            self.playing = None;
            cx.notify();
        }
    }

    /// A `.cube` file becomes one of the looks.
    fn import(&self) -> AnyElement {
        let models = self.models.clone();
        Button::icon("import-lut", Icon::Plus, "Import a LUT")
            .on_press(move |_, window, cx| choose_files(&models, window, cx))
            .into_any_element()
    }

    fn heading(&self, group: Group, cx: &App) -> AnyElement {
        let name = group.name();
        let title = words(name, theme::BODY, theme::TEXT_2)
            .id(name)
            .role(Role::Heading)
            .aria_label(name);
        div()
            .flex()
            .items_center()
            .justify_between()
            .flex_none()
            .h(px(36.0))
            .child(title)
            .when(group == Group::Transitions, |it| it.child(length(cx)))
            .when(group == Group::Looks, |it| it.child(self.import()))
            .into_any_element()
    }

    fn group(
        &self,
        group: Group,
        query: &str,
        board: &Board,
        target: &[&Clip],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let own = luts_of(&board.project).filter(|_| group == Group::Looks);
        let own = own.map(|lut| Applied::Lut(lut.clone())).enumerate();
        let own = own.map(|(at, lut)| (self.tiles.len() + at, lut));
        let tiles = self.tiles.iter().enumerate();
        let tiles = tiles.filter(|(_, (of, _))| *of == group);
        let tiles = tiles.map(|(at, (_, applied))| (at, applied.clone()));
        let is_found = |applied: &Applied| applied.name().to_lowercase().contains(query);
        let shown = own.chain(tiles).filter(|(_, applied)| is_found(applied));
        let shown: Vec<(usize, Applied)> = shown.collect();
        if shown.is_empty() {
            return Vec::new();
        }
        vec![
            self.heading(group, cx),
            self.sheet(group.name(), &shown, (board, target), cx),
        ]
    }
}

/// How long the next transitions are.
fn length(cx: &App) -> AnyElement {
    let now = preferences(cx).transition_seconds;
    let place = now.map_or(Some(0), |now| {
        let place = TRANSITION_SECONDS
            .iter()
            .position(|seconds| *seconds == now);
        place.map(|place| place + 1)
    });
    let names = TRANSITION_SECONDS
        .iter()
        .map(|seconds| format!("{seconds} s"));
    let names = std::iter::once("Usual length".to_string()).chain(names);
    Select::new(
        "transition-length",
        "Length of new transitions",
        names,
        place,
        |index, _, cx| {
            let seconds = index.checked_sub(1).map(|index| TRANSITION_SECONDS[index]);
            prefer(cx, |it| it.transition_seconds = seconds);
        },
    )
    .plain()
    .into_any_element()
}

impl Render for EffectLibrary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_shown = self.models.desk.read(cx).section == Section::Effects;
        let board = self.models.session.read(cx).kept_board();
        let mut body = Vec::new();
        if is_shown {
            self.read_plugins_once(cx);
        }
        if let Some(board) = board.filter(|_| is_shown) {
            if !self.models.transport.read(cx).is_playing() {
                self.follow(&board, cx);
            }
            let query = self.typed(cx);
            let session = self.models.session.read(cx);
            let playhead = self.models.transport.read(cx).frame();
            let cut = session.cut.as_ref().and_then(|cut| board.clip(cut));
            let clips = chosen_clips(&board, &session.selected, playhead);
            let cut: Vec<&Clip> = cut.into_iter().collect();
            for group in Group::ALL {
                if self.only.is_none_or(|only| only == group) {
                    let target = match group {
                        Group::Transitions => &cut,
                        _ => &clips,
                    };
                    body.extend(self.group(group, &query, &board, target, cx));
                }
            }
            if body.is_empty() {
                let nothing = format!("Nothing here is called \u{201c}{query}\u{201d}.");
                let nothing = words(nothing, theme::SMALL, theme::TEXT_3);
                let nothing = nothing.whitespace_normal().pt(px(8.0));
                body.push(nothing.into_any_element());
            }
        }
        let field = TextField::new("Search effects", &self.input).with_icon(Icon::Search);
        let list = div()
            .id("effects")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(SIDE))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .children(body);
        div()
            .id("effect-library")
            .role(Role::Group)
            .aria_label(SharedString::from("Effects"))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(div().flex_none().px(px(SIDE)).pb(px(4.0)).child(field))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .child(Scrollbar::new("effects-bar", &self.scroll)),
            )
    }
}
