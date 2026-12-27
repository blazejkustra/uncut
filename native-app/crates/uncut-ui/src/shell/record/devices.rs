//! Simulators, emulators and phones, which the user's own Argent records.

use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_protocol::{
    ARGENT_INSTALL, CaptureBoot, CaptureDevice, CaptureDevices, CaptureOptions, CaptureRecord,
    CaptureStart, CaptureStarted, CaptureState, CaptureStop, DeviceRecording, Nothing, Orientation,
    RecordFlow, Refusal, SavedTake, StartCapture, WhichDevice, call,
};

use super::{row, rows};
use crate::assets::Icon;
use crate::desk::{Models, Section};
use crate::menus::show_media;
use crate::parts::{
    Button, Look as _, Popups, Select, Switch, TextField, Toast, icon, ring, words,
};
use crate::theme;

const LOOK_AGAIN: Duration = Duration::from_secs(8);
/// A longer list can be searched.
const SEEN_AT_ONCE: usize = 5;
const LENGTHS: [f64; 6] = [15.0, 30.0, 60.0, 120.0, 300.0, 600.0];
const LENGTH_NAMES: [&str; 6] = [
    "15 seconds",
    "30 seconds",
    "1 minute",
    "2 minutes",
    "5 minutes",
    "10 minutes",
];
const ORIENTATIONS: [(Option<Orientation>, &str); 5] = [
    (None, "As it is"),
    (Some(Orientation::Portrait), "Upright"),
    (Some(Orientation::LandscapeLeft), "On its left side"),
    (Some(Orientation::LandscapeRight), "On its right side"),
    (Some(Orientation::PortraitUpsideDown), "Upside down"),
];

pub struct Devices {
    models: Models,
    state: Option<Result<CaptureState, SharedString>>,
    chosen: Option<String>,
    flow: Option<String>,
    length: usize,
    orientation: usize,
    app: Entity<InputState>,
    search: Entity<InputState>,
    shows_touches: bool,
    cuts_still_parts: bool,
    /// The device something is asked of now, and what.
    waits: Option<(String, &'static str)>,
    looking: Option<Task<()>>,
}

impl Devices {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.desk, |this, _, cx| this.follow_the_section(cx))
            .detach();
        let app = cx.new(|cx| InputState::new(window, cx).placeholder("com.example.app"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self {
            models,
            state: None,
            chosen: None,
            flow: None,
            length: 3,
            orientation: 0,
            app,
            search,
            shows_touches: true,
            cuts_still_parts: false,
            waits: None,
            looking: None,
        }
    }

    fn follow_the_section(&mut self, cx: &mut Context<Self>) {
        let is_shown = self.models.desk.read(cx).section == Section::Record;
        if !is_shown {
            self.looking = None;
        } else if self.looking.is_none() {
            self.look(cx);
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let state = call::<CaptureDevices>(&client, Nothing {}).await;
                let taken = this.update(cx, |this, cx| {
                    this.state = Some(state.map_err(|refusal| refusal.message.into()));
                    cx.notify();
                });
                if taken.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    fn known(&self) -> Option<&CaptureState> {
        self.state.as_ref()?.as_ref().ok()
    }

    /// The chosen device, else one that is recorded now, else the first that can be.
    fn device(&self) -> Option<&CaptureDevice> {
        let state = self.known()?;
        let named = |id: &String| state.devices.iter().find(|device| device.id == *id);
        let recorded = || state.recording.first().and_then(|it| named(&it.device));
        let ready = || state.devices.iter().find(|device| device.recordable);
        let chosen = self.chosen.as_ref().and_then(named);
        chosen.or_else(recorded).or_else(ready)
    }

    fn is_recorded(&self, device: &str) -> bool {
        let known = self.known();
        known.is_some_and(|state| state.recording.iter().any(|it| it.device == device))
    }

    /// Asks the service, says what is done, and looks at the devices again.
    fn ask<T: 'static>(
        &mut self,
        device: String,
        doing: &'static str,
        answer: impl Future<Output = Result<T, Refusal>> + 'static,
        done: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.waits = Some((device, doing));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                this.waits = None;
                match answer {
                    Ok(answer) => done(this, answer, window, cx),
                    Err(refusal) => {
                        Popups::toast(Toast::error(refusal.message), window, cx);
                    }
                }
                this.look(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn boot(&mut self, device: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        let which = WhichDevice {
            device: device.clone(),
        };
        let answer = call::<CaptureBoot>(&client, which);
        self.ask(
            device,
            "Starting",
            answer,
            |this, booted, _, _| this.chosen = Some(booted.device),
            window,
            cx,
        );
    }

    fn record(&mut self, device: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        let orientation = ORIENTATIONS[self.orientation].0;
        let app = self.app.read(cx).value().trim().to_string();
        let bundle_id = (!app.is_empty()).then_some(app);
        if let Some(flow) = self.flow.clone() {
            let asked = RecordFlow {
                device: device.clone(),
                flow,
                show_touches: Some(self.shows_touches),
                orientation,
                bundle_id,
            };
            let answer = call::<CaptureRecord>(&client, asked);
            self.ask(
                device,
                "Recording the flow",
                answer,
                Self::saved,
                window,
                cx,
            );
            return;
        }
        let options = CaptureOptions {
            show_touches: Some(self.shows_touches),
            trim_static: Some(self.cuts_still_parts),
            max_seconds: Some(LENGTHS[self.length]),
            orientation,
            bundle_id,
        };
        let asked = StartCapture {
            device: device.clone(),
            options: Some(options),
        };
        let answer = call::<CaptureStart>(&client, asked);
        self.ask(device, "Starting", answer, Self::started, window, cx);
    }

    fn stop(&mut self, device: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        let stopped = device.clone();
        let which = WhichDevice {
            device: device.clone(),
        };
        let answer = call::<CaptureStop>(&client, which);
        let done = move |this: &mut Self, take, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(Ok(state)) = &mut this.state {
                state.recording.retain(|it| it.device != stopped);
            }
            this.saved(take, window, cx);
        };
        self.ask(device, "Saving", answer, done, window, cx);
    }

    fn started(&mut self, started: CaptureStarted, _: &mut Window, _: &mut Context<Self>) {
        if let Some(Ok(state)) = &mut self.state {
            state.recording.push(DeviceRecording {
                device: started.device,
                started_at: started.started_at,
                flow: None,
            });
        }
    }

    fn saved(&mut self, take: SavedTake, window: &mut Window, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let show = move |window: &mut Window, cx: &mut gpui::App| {
            show_media(take.media_id.clone(), &models, window, cx);
        };
        let toast = Toast::new(format!("{} is in Media.", take.name));
        Popups::toast(toast.action("Show", std::rc::Rc::new(show)), window, cx);
    }

    fn missing(&self) -> AnyElement {
        let command = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(36.0))
            .pl(px(12.0))
            .pr(px(4.0))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .child(
                words(ARGENT_INSTALL, theme::SMALL, theme::TEXT)
                    .code()
                    .truncate(),
            )
            .child(
                Button::icon("copy-argent", Icon::Copy, "Copy the command").on_press(
                    |_, window, cx| {
                        let command = ClipboardItem::new_string(ARGENT_INSTALL.into());
                        cx.write_to_clipboard(command);
                        Popups::toast(Toast::new("Copied. Paste it in Terminal."), window, cx);
                    },
                ),
            );
        let text = "Argent records simulators, emulators and phones. It isn't on this Mac yet.";
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(words(text, theme::BODY, theme::TEXT_2).whitespace_normal())
            .child(command)
            .into_any_element()
    }

    fn device_row(&self, device: &CaptureDevice, cx: &mut Context<Self>) -> AnyElement {
        let is_chosen = self.device().is_some_and(|it| it.id == device.id);
        let waits = self.waits.as_ref().filter(|(id, _)| *id == device.id);
        let about: SharedString = match (waits, self.is_recorded(&device.id)) {
            (Some((_, doing)), _) => (*doing).into(),
            (None, true) => "Recording".into(),
            (None, false) if device.recordable => "Ready".into(),
            (None, false) if device.bootable => "Off".into(),
            _ => device.reason.clone().unwrap_or(device.state.clone()).into(),
        };
        let id = device.id.clone();
        let boot = (device.bootable && !device.recordable && waits.is_none()).then(|| {
            let id = id.clone();
            Button::quiet(SharedString::from(format!("boot {id}")), "Turn on")
                .named(format!("Turn on {}", device.name))
                .height(theme::DENSE)
                .on_press(cx.listener(move |this, _, window, cx| {
                    this.boot(id.clone(), window, cx);
                }))
        });
        let can = device.recordable;
        div()
            .id(SharedString::from(format!("device {id}")))
            .role(Role::RadioButton)
            .aria_label(format!("{}, {about}", device.name))
            .aria_toggled(is_chosen.into())
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(10.0))
            .py(px(6.0))
            .rounded(theme::RADIUS_ROW)
            .focus_visible(ring)
            .when(is_chosen, |it| it.bg(theme::ACTIVE))
            .when(can, |it| {
                it.tab_index(0)
                    .cursor_pointer()
                    .when(!is_chosen, |it| it.hover(|style| style.bg(theme::HOVER)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.chosen = Some(id.clone());
                        cx.notify();
                    }))
            })
            .child(icon(Icon::Phone, 16.0, theme::TEXT_3))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(words(device.name.clone(), theme::BODY, theme::TEXT).truncate())
                    .child(words(about, theme::SMALL, theme::TEXT_3).truncate()),
            )
            .children(boot)
            .into_any_element()
    }

    fn options(&self, flows: &[String], cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let flow_names = std::iter::once("None".to_string()).chain(flows.iter().cloned());
        let flow_names: Vec<_> = flow_names.collect();
        let flow = self.flow.as_ref();
        let at = flow.and_then(|flow| flow_names.iter().position(|name| name == flow));
        let flows = (flow_names.len() > 1).then(|| {
            let (view, names) = (view.clone(), flow_names.clone());
            let pick = move |index: usize, _: &mut Window, cx: &mut gpui::App| {
                view.update(cx, |this, cx| {
                    this.flow = names.get(index).filter(|_| index > 0).cloned();
                    cx.notify();
                });
            };
            let select = Select::new("flow", "Flow", flow_names, Some(at.unwrap_or(0)), pick);
            row("Replay a flow", select)
        });
        let length = self.flow.is_none().then(|| {
            let view = view.clone();
            let pick = move |index, _: &mut Window, cx: &mut gpui::App| {
                view.update(cx, |this, cx| {
                    this.length = index;
                    cx.notify();
                });
            };
            let select = Select::new("most", "Longest", LENGTH_NAMES, Some(self.length), pick);
            row("At most", select)
        });
        let orientation = {
            let (view, names) = (view.clone(), ORIENTATIONS.map(|(_, name)| name));
            let pick = move |index, _: &mut Window, cx: &mut gpui::App| {
                view.update(cx, |this, cx| {
                    this.orientation = index;
                    cx.notify();
                });
            };
            let select = Select::new("held", "Held", names, Some(self.orientation), pick);
            row("How it is held", select)
        };
        let touches = {
            let view = view.clone();
            let flip = move |on, _: &mut Window, cx: &mut gpui::App| {
                view.update(cx, |this, cx| {
                    this.shows_touches = on;
                    cx.notify();
                });
            };
            row(
                "Show touches",
                Switch::new("touches", "Show touches", self.shows_touches, flip),
            )
        };
        let cuts = self.flow.is_none().then(|| {
            let flip = move |on, _: &mut Window, cx: &mut gpui::App| {
                view.update(cx, |this, cx| {
                    this.cuts_still_parts = on;
                    cx.notify();
                });
            };
            let name = "Cut parts where nothing moves";
            row(
                name,
                Switch::new("still-parts", name, self.cuts_still_parts, flip),
            )
        });
        let app = div()
            .w(px(150.0))
            .child(TextField::new("App to open first", &self.app));
        rows()
            .children(flows)
            .children(length)
            .child(orientation)
            .child(row("App to open first", app))
            .child(touches)
            .children(cuts)
            .into_any_element()
    }

    fn button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let device = self.device()?;
        let id = device.id.clone();
        let waits = self.waits.as_ref().map(|(_, doing)| *doing);
        let has_project = self.models.session.read(cx).open().is_some();
        if self.is_recorded(&id) && self.flow.is_none() {
            let stop = Button::primary("stop-device", "Stop")
                .disabled(waits)
                .on_press(cx.listener(move |this, _, window, cx| {
                    this.stop(id.clone(), window, cx);
                }));
            return Some(stop.into_any_element());
        }
        let obstacle = waits.or((!has_project).then_some("Open a project first"));
        let obstacle = obstacle.or((!device.recordable).then_some("Turn it on first"));
        let label = format!("Record {}", super::shortened(&device.name, 20));
        let start = Button::secondary("record-device", label)
            .disabled(obstacle)
            .on_press(cx.listener(move |this, _, window, cx| {
                this.record(id.clone(), window, cx);
            }));
        Some(start.into_any_element())
    }
}

impl Render for Devices {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.state {
            None => words("Looking for devices…", theme::BODY, theme::TEXT_3).into_any_element(),
            Some(Err(problem)) => words(problem.clone(), theme::BODY, theme::TEXT_2)
                .whitespace_normal()
                .into_any_element(),
            Some(Ok(state)) if !state.installed => self.missing(),
            Some(Ok(state)) => {
                let (devices, flows) = (state.devices.clone(), state.flows.clone());
                let problem = state.problem.clone();
                let problem =
                    problem.map(|it| words(it, theme::BODY, theme::ERROR).whitespace_normal());
                let is_empty = devices.is_empty();
                let nothing = (is_empty && problem.is_none()).then(|| {
                    let text = "No simulator, emulator or phone is connected.";
                    words(text, theme::BODY, theme::TEXT_2).whitespace_normal()
                });
                let is_long = devices.len() > SEEN_AT_ONCE;
                let search = is_long.then(|| {
                    TextField::new("Search devices", &self.search).with_icon(Icon::Search)
                });
                let wanted = self.search.read(cx).value().trim().to_lowercase();
                let is_wanted = |device: &&CaptureDevice| {
                    !is_long || device.name.to_lowercase().contains(&wanted)
                };
                let list = devices.iter().filter(is_wanted);
                let list: Vec<_> = list.map(|it| self.device_row(it, cx)).collect();
                let list = div()
                    .id("devices")
                    .role(Role::RadioGroup)
                    .aria_label("Devices")
                    .mx(px(-10.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .children(list);
                let options = (!is_empty).then(|| self.options(&flows, cx));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .children(problem)
                    .children(nothing)
                    .children(search)
                    .child(list)
                    .children(options)
                    .children(self.button(cx).map(|button| div().flex().child(button)))
                    .into_any_element()
            }
        };
        let again = Button::icon("look-for-devices", Icon::Reset, "Look for devices again")
            .height(theme::DENSE)
            .icon_size(14.0)
            .on_press(cx.listener(|this, _, _, cx| this.look(cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        words("Phones and simulators", theme::BODY, theme::TEXT)
                            .font_weight(theme::MEDIUM),
                    )
                    .child(again),
            )
            .child(content)
    }
}
