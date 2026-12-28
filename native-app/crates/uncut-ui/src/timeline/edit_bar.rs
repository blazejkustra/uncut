//! The bar over the timeline: tools, the selected item's main values, and how the lanes look.

use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use uncut_core::sound::mix_note;
use uncut_model::Id;

use super::board::{Board, Clip};
use super::cut_bar::cut_values;
use super::geometry::LaneSize;
use crate::assets::Icon;
use crate::commands::run;
use crate::desk::Models;
use crate::keymap::{Command, key_for};
use crate::menus::{Act, key_text, leave_sequence, selection_menu};
use crate::number;
use crate::parts::{Button, Change, Item, Look as _, Popups, Slider, words};
use crate::preferences::{on_preferences, prefer, preferences};
use crate::stage::{Tool, redraw_unless_scrolled};
use crate::theme;
use crate::transport::redraw_when_still;
use crate::values::{Value, fitting, is_sound, leader, value_field, values_of};

const TOOLS_ROOM: f32 = 184.0;
const LOOK_ROOM: f32 = 414.0;
const NAME_ROOM: f32 = 130.0;

pub struct EditBar {
    models: Models,
}

impl EditBar {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        redraw_unless_scrolled(&models.stage, cx);
        on_preferences(cx, |_, cx| cx.notify());
        redraw_when_still(&models.transport, cx);
        let mut followed = false;
        cx.observe(&models.talk, move |_, talk, cx| {
            let follows = talk.read(cx).follows;
            if follows != followed {
                followed = follows;
                cx.notify();
            }
        })
        .detach();
        Self { models }
    }

    fn tools(&self, cx: &App) -> impl IntoElement + use<> {
        let current = self.models.stage.read(cx).tool;
        let tool = |id: &'static str, icon, name: &'static str, tool, command| {
            let models = self.models.clone();
            Button::icon(id, icon, name)
                .key(SharedString::from(key_for(command, cx)))
                .selected(current == tool)
                .on_press(move |_, window, cx| run(command, &models, window, cx))
        };
        div()
            .id("tools")
            .role(Role::Toolbar)
            .aria_label("Tools")
            .flex()
            .flex_none()
            .gap(px(2.0))
            .child(tool(
                "select",
                Icon::Select,
                "Select",
                Tool::Select,
                Command::ToolSelect,
            ))
            .child(tool(
                "blade",
                Icon::Blade,
                "Blade",
                Tool::Blade,
                Command::ToolBlade,
            ))
            .child(tool(
                "slip",
                Icon::Slip,
                "Slip",
                Tool::Slip,
                Command::ToolSlip,
            ))
            .child(tool(
                "roll",
                Icon::Roll,
                "Roll",
                Tool::Roll,
                Command::ToolRoll,
            ))
            .child(tool(
                "hand",
                Icon::Hand,
                "Hand",
                Tool::Hand,
                Command::ToolHand,
            ))
    }

    /// Which sequence is opened, and the way back to the timeline around it.
    fn way_back(&self, cx: &App) -> Option<AnyElement> {
        let session = self.models.session.read(cx);
        let mut opened = session.opened();
        let here = opened.pop()?;
        let around = opened.pop().unwrap_or_else(|| session.name());
        let models = self.models.clone();
        let back = Button::quiet("leave-sequence", around.clone())
            .named(format!("Back to {around}"))
            .with_icon(Icon::Back)
            .on_press(move |_, _, cx| leave_sequence(&models, cx));
        let way = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .pr(px(14.0))
            .child(back)
            .child(words("/", theme::BODY, theme::TEXT_3))
            .child(name(here));
        Some(way.into_any_element())
    }

    fn values(&self, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let session = self.models.session.read(cx);
        let Some(board) = session.board() else {
            return Vec::new();
        };
        if let Some(gap) = &session.gap {
            let length = number::seconds((gap.to - gap.from) / board.fps);
            return vec![name("Gap"), fact("Length", length), self.close_gap(cx)];
        }
        if let Some(cut) = &session.cut {
            let mut shown = vec![name("Cut")];
            shown.extend(cut_values(&self.models, &board, cut, cx));
            return shown;
        }
        let leader = leader(&board, &session.selected);
        let Some(clip) = leader else {
            return self.no_selection(&board, cx);
        };
        let mates = board.with_mates(clip.id());
        let others = session.selected.iter().filter(|id| !mates.contains(id));
        if others.count() > 0 {
            return self.several(&board, &session.selected, cx);
        }
        let room = f32::from(window.viewport_size().width) - TOOLS_ROOM - LOOK_ROOM - NAME_ROOM;
        let values = fitting(values_of(&board, clip), room);
        let ids = [clip.item.id.clone()];
        let mut shown = vec![name(clip.name.clone())];
        for value in values {
            shown.push(value_field(&self.models, &board, &ids, value, cx).into_any_element());
        }
        shown.push(self.more());
        shown
    }

    fn several(&self, board: &Board, selected: &[Id], cx: &App) -> Vec<AnyElement> {
        let clips: Vec<&Clip> = selected.iter().filter_map(|id| board.clip(id)).collect();
        let from = clips.iter().map(|clip| clip.start).fold(f64::MAX, f64::min);
        let to = clips.iter().map(|clip| clip.end()).fold(0.0, f64::max);
        let mut shown = vec![
            name(format!("{} items", clips.len())),
            fact("Length", number::seconds((to - from) / board.fps)),
        ];
        let (sounds, pictures): (Vec<&Clip>, Vec<&Clip>) =
            clips.into_iter().partition(|clip| is_sound(board, clip));
        let (value, of) = match pictures.is_empty() {
            true => (Value::Volume, sounds),
            false => (Value::Opacity, pictures),
        };
        let ids: Vec<Id> = of.iter().map(|clip| clip.item.id.clone()).collect();
        shown.push(value_field(&self.models, board, &ids, value, cx).into_any_element());
        shown
    }

    fn close_gap(&self, cx: &App) -> AnyElement {
        let models = self.models.clone();
        Button::quiet("close-gap", "Close gap")
            .key(key_text(Act::Delete, cx))
            .on_press(move |_, window, cx| run(Command::Delete, &models, window, cx))
            .into_any_element()
    }

    fn more(&self) -> AnyElement {
        let models = self.models.clone();
        Button::icon("more", Icon::More, "More for this item")
            .on_press(move |press, window, cx| {
                let entries = selection_menu(&models, press.bounds.bottom_left(), cx);
                Popups::menu_under(press, entries, window, cx);
            })
            .into_any_element()
    }

    fn no_selection(&self, board: &Board, cx: &App) -> Vec<AnyElement> {
        let stage = self.models.stage.read(cx);
        let time = |frame: f64| number::timecode_text(frame, board.fps);
        if stage.mark_in.is_none() && stage.mark_out.is_none() {
            let length = number::clock(board.end / board.fps);
            let what = match self.models.session.read(cx).is_inside() {
                true => "Sequence length",
                false => "Project length",
            };
            return vec![
                fact(what, length),
                fact("Frame rate", format!("{} fps", board.fps)),
            ];
        }
        let from = stage.mark_in.unwrap_or(0.0);
        let to = stage.mark_out.unwrap_or(board.end);
        let stage = self.models.stage.clone();
        let clear = Button::quiet("clear-marks", "Clear").on_press(move |_, _, cx| {
            stage.update(cx, |stage, cx| stage.set_marks(None, None, cx));
        });
        vec![
            fact("In", time(from)),
            fact("Out", time(to)),
            fact("Length", number::seconds((to - from) / board.fps)),
            clear.into_any_element(),
        ]
    }

    fn look(&self, cx: &App) -> impl IntoElement + use<> {
        let stage = self.models.stage.read(cx);
        let (range, scale) = (stage.range(), stage.scale());
        let (snapping, linking, size) = (stage.snapping, stage.linking, stage.lane_size);
        let toggles = |change: fn(&mut crate::stage::Stage)| {
            let stage = self.models.stage.clone();
            move |_: &crate::parts::Press, _: &mut Window, cx: &mut App| {
                stage.update(cx, |stage, cx| {
                    change(stage);
                    cx.notify();
                });
            }
        };
        let (zoomed, fitted, sized) = (
            self.models.clone(),
            self.models.clone(),
            self.models.stage.clone(),
        );
        div()
            .id("timeline-look")
            .role(Role::Toolbar)
            .aria_label("Timeline view")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.0))
            .child(
                Button::icon("snapping", Icon::Snap, "Snapping")
                    .on(snapping)
                    .on_press(|_, _, cx| prefer(cx, |it| it.snapping = !it.snapping)),
            )
            .child(
                Button::icon("linking", Icon::Link, "Linked selection")
                    .on(linking)
                    .on_press(toggles(|stage| stage.linking = !stage.linking)),
            )
            .child(
                Button::icon("skimming", Icon::Skim, "Skimming")
                    .on(preferences(cx).skimming)
                    .on_press(|_, _, cx| prefer(cx, |it| it.skimming = !it.skimming)),
            )
            .child(self.follow(cx))
            .child(
                Button::icon("lanes-size", Icon::Lanes, "Lane size").on_press(
                    move |press, window, cx| {
                        let entries = LaneSize::ALL.map(|it| {
                            let stage = sized.clone();
                            Item::new(it.name(), move |_, cx| {
                                stage.update(cx, |stage, cx| stage.set_lane_size(it, cx));
                            })
                            .checked(it == size)
                            .into()
                        });
                        Popups::menu_under_right(press, entries.into(), window, cx);
                    },
                ),
            )
            .child(div().w(px(16.0)))
            .child(
                Slider::new(
                    "zoom",
                    "Zoom",
                    (0.0, 1.0),
                    range.slider(scale.per_frame),
                    move |change, _, cx| {
                        let (Change::Drag(to) | Change::Set(to)) = change else {
                            return;
                        };
                        let playhead = zoomed.transport.read(cx).frame();
                        zoomed.stage.update(cx, |stage, cx| {
                            let x = stage.anchor(playhead);
                            stage.zoom_to(range.at_slider(to), x, cx);
                        });
                    },
                )
                .width(104.0),
            )
            .child(div().w(px(4.0)))
            .child(
                Button::quiet("fit", "Fit")
                    .named("Fit the project")
                    .key(key_text(Act::Fit, cx))
                    .size(theme::SMALL)
                    .colour(theme::TEXT_2)
                    .on_press(move |_, window, cx| run(Command::Fit, &fitted, window, cx)),
            )
            .child(self.mixer(false))
    }

    fn follow(&self, cx: &App) -> impl IntoElement + use<> {
        let talk = self.models.talk.clone();
        let follows = talk.read(cx).follows;
        Button::icon("follow", Icon::Follow, "Follow agent")
            .on(follows)
            .on_press(move |_, _, cx| talk.update(cx, |talk, cx| talk.follow(!follows, cx)))
    }

    fn mixer(&self, is_on: bool) -> impl IntoElement + use<> {
        let stage = self.models.stage.clone();
        Button::quiet("mixer", "Mixer")
            .with_icon(Icon::Mixer)
            .size(theme::SMALL)
            .colour(theme::TEXT_2)
            .on(is_on)
            .on_press(move |_, _, cx| {
                stage.update(cx, |stage, cx| {
                    stage.shows_mixer = !stage.shows_mixer;
                    cx.notify();
                });
            })
    }

    /// Over the Mixer the tools of the lanes have nothing to work on.
    fn over_mixer(&self, cx: &App) -> impl IntoElement + use<> {
        let board = self.models.session.read(cx).board();
        let note = board.and_then(|board| mix_note(&board.project));
        let note = note.map(|note| {
            words(note.clone(), theme::SMALL, theme::TEXT_2)
                .id("mix-note")
                .role(Role::Status)
                .aria_label(note)
                .min_w_0()
                .truncate()
        });
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(14.0))
            .pl(px(2.0))
            .child(name("Mixer"))
            .children(note)
            .child(div().flex_1())
            .child(self.mixer(true))
    }
}

fn name(text: impl Into<SharedString>) -> AnyElement {
    words(text, theme::BODY, theme::TEXT)
        .font_weight(theme::MEDIUM)
        .max_w(px(160.0))
        .truncate()
        .into_any_element()
}

fn fact(name: &'static str, value: impl Into<SharedString>) -> AnyElement {
    let value = value.into();
    div()
        .id(name)
        .role(Role::Label)
        .aria_label(format!("{name}, {value}"))
        .flex()
        .flex_none()
        .gap(px(6.0))
        .child(words(name, theme::SMALL, theme::TEXT_3))
        .child(
            words(value, theme::SMALL, theme::TEXT)
                .font_weight(theme::MEDIUM)
                .figures(),
        )
        .into_any_element()
}

impl Render for EditBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = div()
            .id("edit-bar")
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .px(px(10.0))
            .bg(theme::PANEL)
            .border_t_1()
            .border_color(theme::HAIRLINE);
        if self.models.stage.read(cx).shows_mixer {
            return bar.child(self.over_mixer(cx));
        }
        let values = self.values(window, cx);
        bar.child(
            div()
                .flex()
                .min_w_0()
                .items_center()
                .children(self.way_back(cx))
                .child(self.tools(cx))
                .child(
                    div()
                        .id("values")
                        .role(Role::Group)
                        .aria_label("Selection")
                        .flex()
                        .min_w_0()
                        .items_center()
                        .gap(px(14.0))
                        .pl(px(26.0))
                        .children(values),
                ),
        )
        .child(self.look(cx))
    }
}
