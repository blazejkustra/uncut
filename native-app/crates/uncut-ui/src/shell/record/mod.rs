//! The library's Record section: what is recorded of this Mac, how it looks, and what becomes of it.

mod again;
mod devices;
mod floating;
mod meter;
mod picker;
mod unfinished;

use gpui::{
    AnyElement, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Window, div, img, px, relative,
};
use uncut_core::plan::{CameraPlace, LayoutBox, layout_boxes};
use uncut_media::capture::{Access, Device, Right};
use uncut_protocol::MultiLayout;

pub(crate) use self::again::shoot_again;
use self::devices::Devices;
#[cfg(feature = "driver")]
pub use self::floating::Bar;
pub use self::floating::{open_bar, open_count, where_is};
pub(in crate::shell) use self::meter::meter;
pub(crate) use self::picker::open_for_agent;
use self::unfinished::Unfinished;
use crate::assets::Icon;
use crate::desk::Models;
use crate::leaving;
use crate::parts::{
    Button, Look as _, Notice, Scrollbar, Select, Switch, bottom_fade, icon, words,
};
use crate::recording::{Phase, Pick, Recording};
use crate::theme;

const SIDE: f32 = 16.0;
const OPEN_AGAIN: &str = "Open Uncut again";
const NONE_FOUND: &str = "None found";
const LAYOUTS: [(MultiLayout, CameraPlace, &str); 5] = [
    (
        MultiLayout::BottomRight,
        CameraPlace::BottomRight,
        "Bottom right",
    ),
    (
        MultiLayout::BottomLeft,
        CameraPlace::BottomLeft,
        "Bottom left",
    ),
    (MultiLayout::TopRight, CameraPlace::TopRight, "Top right"),
    (MultiLayout::TopLeft, CameraPlace::TopLeft, "Top left"),
    (
        MultiLayout::Beside,
        CameraPlace::Beside,
        "Beside the screen",
    ),
];

pub struct Record {
    models: Models,
    recording: Entity<Recording>,
    devices: Entity<Devices>,
    unfinished: Entity<Unfinished>,
    scroll: ScrollHandle,
}

impl Record {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let recording = cx.new(|cx| Recording::new(&models, window, cx));
        cx.observe(&recording, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        let devices = cx.new(|cx| Devices::new(models.clone(), window, cx));
        cx.observe(&devices, |_, _, cx| cx.notify()).detach();
        let unfinished = cx.new(|cx| Unfinished::new(&recording, cx));
        Self {
            models,
            recording,
            devices,
            unfinished,
            scroll: ScrollHandle::new(),
        }
    }

    /// Over the library, as long as takes wait for an answer.
    pub fn unfinished(&self) -> Entity<Unfinished> {
        self.unfinished.clone()
    }

    fn canvas(&self, cx: &Context<Self>) -> (f64, f64) {
        let board = self.models.session.read(cx).kept_board();
        board.map_or((1920.0, 1080.0), |board| {
            let canvas = &board.project.canvas;
            (canvas.width, canvas.height)
        })
    }

    /// The film as the take will look in it.
    fn preview(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (width, height) = self.canvas(cx);
        let recording = self.recording.read(cx);
        let choice = recording.wanted();
        let (has_screen, has_camera) = (choice.source.is_some(), choice.camera.is_on());
        if !has_screen && !has_camera {
            return None;
        }
        let of_layout = LAYOUTS.iter().find(|(it, ..)| *it == choice.layout);
        let place = of_layout.map(|(_, place, _)| *place).unwrap_or_default();
        let whole = LayoutBox {
            x: 0.0,
            y: 0.0,
            width,
            height,
            fills: false,
            radius: 0.0,
        };
        let (screen, camera) = match has_screen {
            true => layout_boxes(place, width, height),
            false => (
                None,
                LayoutBox {
                    fills: true,
                    ..whole
                },
            ),
        };
        let part = |it: LayoutBox, picture: Option<_>, name: Icon| {
            let round = it.radius > 0.0;
            let ground = if round { theme::RAISED } else { theme::STAGE };
            let shape = |it: Div| match round {
                true => it.rounded_full(),
                false => it,
            };
            let inside = match picture {
                Some(picture) => {
                    let fit = match it.fills {
                        true => gpui::ObjectFit::Cover,
                        false => gpui::ObjectFit::Contain,
                    };
                    let picture = img(picture).size_full().object_fit(fit);
                    let picture = if round {
                        picture.rounded_full()
                    } else {
                        picture
                    };
                    picture.into_any_element()
                }
                None => icon(name, 18.0, theme::TEXT_3).into_any_element(),
            };
            shape(div())
                .absolute()
                .left(relative((it.x / width) as f32))
                .top(relative((it.y / height) as f32))
                .w(relative((it.width / width) as f32))
                .h(relative((it.height / height) as f32))
                .overflow_hidden()
                .bg(ground)
                .flex()
                .items_center()
                .justify_center()
                .child(inside)
        };
        let live = &recording.live;
        let screen = has_screen.then(|| {
            part(
                screen.unwrap_or(whole),
                live.source().cloned(),
                Icon::Machines,
            )
        });
        let camera = has_camera.then(|| part(camera, live.seen().cloned(), Icon::Camera));
        let tall = height > width;
        let picture = div()
            .id("record-preview")
            .role(Role::Image)
            .aria_label("What is recorded")
            .relative()
            .overflow_hidden()
            .rounded(theme::RADIUS_ROW)
            .bg(theme::STAGE)
            .aspect_ratio((width / height) as f32);
        let picture = if tall {
            picture.h(px(240.0))
        } else {
            picture.w_full()
        };
        let picture = picture.children(screen).children(camera);
        Some(
            div()
                .flex()
                .justify_center()
                .child(picture)
                .into_any_element(),
        )
    }

    fn source_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let recording = self.recording.clone();
        let read = self.recording.read(cx);
        let name = match (&read.choice().source, read.source()) {
            (None, _) => "Off".into(),
            (Some(_), Some(source)) => source.name.clone(),
            (Some(_), None) => "Choose again".to_string(),
        };
        let button = Button::quiet("record-source", shortened(&name, 26))
            .named(format!("Screen or window, {name}"))
            .size(theme::SMALL)
            .filled()
            .height(theme::DENSE)
            .chevron()
            .on_press(move |_, window, cx| picker::open(&recording, window, cx));
        row("Screen or window", button)
    }

    fn device_row(
        &self,
        name: &'static str,
        devices: Vec<Device>,
        now: Pick,
        set: fn(&mut crate::recording::Choice, Pick),
    ) -> AnyElement {
        let has_choice = !devices.is_empty() || now.is_on();
        let chosen = now.of(&devices);
        let at = devices.iter().position(|device| Some(device) == chosen);
        let at = at.map(|at| at + 1).or((!now.is_on()).then_some(0));
        let names = std::iter::once("Off".to_string());
        let names = names.chain(devices.iter().map(|device| device.name.clone()));
        let names: Vec<_> = names.collect();
        let shown = at.and_then(|at| names.get(at).cloned());
        let shown = shown.unwrap_or_else(|| NONE_FOUND.to_string());
        let recording = self.recording.clone();
        let select = Select::new(name, name, names, at, {
            move |index, _, cx| {
                let pick = match index.checked_sub(1).and_then(|at| devices.get(at)) {
                    Some(device) => Pick::This(device.id.clone()),
                    None => Pick::Off,
                };
                recording.update(cx, |recording, cx| {
                    recording.change(|choice| set(choice, pick), cx);
                });
            }
        });
        let select = select
            .otherwise(NONE_FOUND)
            .shown(shortened(&shown, 26))
            .disabled((!has_choice).then(|| format!("No {} was found", name.to_lowercase())));
        row(name, select)
    }

    fn switch(
        &self,
        name: &'static str,
        is_on: bool,
        set: fn(&mut crate::recording::Choice, bool),
    ) -> AnyElement {
        let recording = self.recording.clone();
        let switch = Switch::new(name, name, is_on, move |on, _, cx| {
            recording.update(cx, |recording, cx| {
                recording.change(|choice| set(choice, on), cx);
            });
        });
        row(name, switch)
    }

    fn layout_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let choice = self.recording.read(cx).wanted();
        if choice.source.is_none() || !choice.camera.is_on() {
            return None;
        }
        let chosen = LAYOUTS.iter().position(|(it, ..)| *it == choice.layout);
        let names = LAYOUTS.map(|(_, _, name)| name);
        let recording = self.recording.clone();
        let select = Select::new(
            "record-layout",
            "Camera position",
            names,
            chosen,
            move |index, _, cx| {
                recording.update(cx, |recording, cx| {
                    recording.change(|choice| choice.layout = LAYOUTS[index].0, cx);
                });
            },
        );
        Some(row("Camera position", select))
    }

    fn sources(&self, cx: &mut Context<Self>) -> AnyElement {
        let (choice, there) = {
            let recording = self.recording.read(cx);
            (recording.choice().clone(), recording.there().clone())
        };
        let level = choice.microphone.of(&there.microphones).map(|_| {
            let live = &self.recording.read(cx).live;
            meter("record-meter", live.level(), live.peak())
        });
        let microphone = self.device_row(
            "Microphone",
            there.microphones,
            choice.microphone,
            |choice, pick| choice.microphone = pick,
        );
        let camera = self.device_row("Camera", there.cameras, choice.camera, |choice, pick| {
            choice.camera = pick
        });
        rows()
            .child(self.source_row(cx))
            .child(camera)
            .children(self.layout_row(cx))
            .child(microphone)
            .children(level)
            .child(
                self.switch("Sound of the Mac", choice.system, |choice, on| {
                    choice.system = on;
                }),
            )
            .into_any_element()
    }

    fn afterwards(&self, cx: &mut Context<Self>) -> AnyElement {
        let choice = self.recording.read(cx).wanted();
        let plays = choice.plays();
        let mutes = plays.then(|| {
            self.switch("Mute it meanwhile", choice.mutes, |choice, on| {
                choice.mutes = on;
            })
        });
        rows()
            .child(
                self.switch("Play the timeline while recording", plays, |choice, on| {
                    choice.plays = Some(on);
                }),
            )
            .children(mutes)
            .child(self.switch(
                "Put the take on the timeline",
                choice.places,
                |choice, on| {
                    choice.places = on;
                },
            ))
            .into_any_element()
    }

    /// Asks for what macOS has to allow, in plain words.
    fn rights(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (right, access) = self.recording.read(cx).missing()?;
        let what = match right {
            Right::Screen => "the screen and the sound of this Mac",
            Right::Camera => "the camera",
            Right::Microphone => "the microphone",
        };
        let text = match access {
            Access::Allowed => return None,
            Access::NotAsked => format!(
                "macOS will ask whether Uncut may record {what}. Nothing is recorded before you \
                 press Record."
            ),
            Access::Refused if right == Right::Screen => format!(
                "macOS doesn't let Uncut record {what}. Turn Uncut on in System Settings, under \
                 Screen & System Audio Recording, and open Uncut again after that."
            ),
            Access::Refused => format!(
                "macOS doesn't let Uncut use {what}. Turn Uncut on in System Settings, then come \
                 back here."
            ),
            Access::Restricted => {
                format!("This Mac is managed, and its rules turn {what} off for apps.")
            }
        };
        let recording = self.recording.clone();
        let button = match access {
            Access::NotAsked => Some(Button::secondary("ask-macos", "Ask macOS").on_press(
                move |_, _, cx| {
                    recording.update(cx, |recording, cx| recording.ask(right, cx));
                },
            )),
            Access::Refused => Some(
                Button::secondary("open-privacy", "Open System Settings")
                    .on_press(move |_, _, cx| recording.read(cx).open_settings(right)),
            ),
            _ => None,
        };
        if access != Access::NotAsked {
            let again = access == Access::Refused && right == Right::Screen;
            let again = again.then(|| {
                Button::secondary("open-again", OPEN_AGAIN)
                    .on_press(|_, _, cx| leaving::open_again(cx))
            });
            let notice = Notice::new("record-rights", text).help(button).then(again);
            return Some(notice.into_any_element());
        }
        Some(
            div()
                .id("record-rights")
                .role(Role::Status)
                .aria_label(text.clone())
                .p(px(12.0))
                .rounded(theme::RADIUS_BLOCK)
                .bg(theme::RAISED)
                .flex()
                .flex_col()
                .items_start()
                .gap(px(10.0))
                .child(words(text, theme::BODY, theme::TEXT_2).whitespace_normal())
                .children(button)
                .into_any_element(),
        )
    }

    fn button(&self, cx: &mut Context<Self>) -> AnyElement {
        let recording = self.recording.read(cx);
        let phase = recording.phase();
        let model = self.recording.clone();
        if phase != Phase::Idle {
            let (label, says) = match phase {
                Phase::Asking => ("Cancel", "macOS asks you now".to_string()),
                Phase::Countdown(left) => ("Cancel", format!("Starts in {left}")),
                Phase::Waiting(_) => ("Cancel", waiting_for(recording)),
                Phase::Saving => ("Stop", "The take is saved".to_string()),
                Phase::Paused => ("Stop", format!("Paused at {}", clock(recording.seconds()))),
                _ => ("Stop", clock(recording.seconds())),
            };
            let waits = (phase == Phase::Saving).then_some("The take is saved now");
            let stop = Button::primary("stop-recording", label)
                .height(theme::MAIN)
                .padding(14.0)
                .disabled(waits)
                .on_press(move |_, _, cx| model.update(cx, Recording::stop));
            return beside(stop, says);
        }
        let start = Button::primary("start-recording", "Record")
            .named("Start recording")
            .height(theme::MAIN)
            .padding(14.0)
            .disabled(recording.obstacle())
            .on_press(move |_, window, cx| {
                model.update(cx, |recording, cx| recording.start(window, cx));
            });
        let subject = match recording.wanted().parts().is_empty() {
            true => String::new(),
            false => recording.subject(),
        };
        beside(start, subject)
    }
}

fn waiting_for(recording: &Recording) -> String {
    let device = recording.awaited();
    format!("Waiting for {}", device.unwrap_or("the devices".into()))
}

fn beside(button: Button, says: String) -> AnyElement {
    let says = (!says.is_empty()).then(|| {
        words(says.clone(), theme::BODY, theme::TEXT_2)
            .figures()
            .id("recording-status")
            .role(Role::Status)
            .aria_label(says)
            .min_w_0()
            .truncate()
    });
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .child(button)
        .children(says)
        .into_any_element()
}

pub(super) fn rows() -> Div {
    div().flex().flex_col().gap(px(4.0))
}

pub(super) fn row(name: impl Into<SharedString>, control: impl IntoElement) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .min_h(px(theme::CONTROL))
        .child(words(name, theme::BODY, theme::TEXT_2).truncate())
        .child(control)
        .into_any_element()
}

fn shortened(text: &str, most: usize) -> String {
    match text.chars().count() > most {
        true => text.chars().take(most - 1).chain(['…']).collect(),
        false => text.to_string(),
    }
}

/// 1:02:03.4
pub(in crate::shell) fn clock(seconds: f64) -> String {
    let tenths = (seconds * 10.0).floor() as u64;
    let (hours, minutes) = (tenths / 36_000, tenths / 600 % 60);
    let rest = tenths % 600;
    let rest = format!("{:02}.{}", rest / 10, rest % 10);
    match hours {
        0 => format!("{minutes}:{rest}"),
        _ => format!("{hours}:{minutes:02}:{rest}"),
    }
}

impl Render for Record {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.recording.read(cx).problem().cloned();
        let problem = problem.map(|problem| Notice::new("recording-problem", problem));
        let line = || div().h(px(1.0)).flex_none().bg(theme::HAIRLINE);
        let settings = div()
            .id("record")
            .role(Role::Form)
            .aria_label("Record")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(SIDE))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .children(self.preview(cx))
            .child(self.sources(cx))
            .child(line())
            .child(self.afterwards(cx))
            .children(self.rights(cx))
            .child(line())
            .child(self.devices.clone());
        let foot = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .px(px(SIDE))
            .py(px(12.0))
            .border_t_1()
            .border_color(theme::HAIRLINE)
            .children(problem)
            .child(self.button(cx));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(settings)
                    .child(bottom_fade(&self.scroll, theme::PANEL))
                    .child(Scrollbar::new("record-scrollbar", &self.scroll)),
            )
            .child(foot)
    }
}

#[cfg(test)]
mod tests {
    use super::clock;

    #[test]
    fn the_clock_of_a_take_counts_tenths() {
        assert_eq!(clock(0.0), "0:00.0");
        assert_eq!(clock(62.37), "1:02.3");
        assert_eq!(clock(3723.99), "1:02:03.9");
    }
}
