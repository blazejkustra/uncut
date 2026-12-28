//! Simulators, emulators and phones, which the user's own Argent records. Only with its plugin.

mod list;
mod shown;

use std::time::Duration;

use gpui::{AppContext as _, Context, Entity, SharedString, Task, Window};
use gpui_kit::component::input::{InputEvent, InputState};
use jiff::Timestamp;
use uncut_protocol::{
    ARGENT_PLUGIN, BootedDevice, CaptureBoot, CaptureDevice, CaptureDevices, CaptureOptions,
    CaptureRecord, CaptureStart, CaptureStarted, CaptureState, CaptureStop, DeviceRecording,
    NO_ARGENT, Nothing, RecordFlow, Refusal, SavedTake, StartCapture, WhichDevice, call,
};

use crate::desk::{Models, Section};
use crate::menus::show_media;
use crate::parts::{Popups, Toast};
use crate::recording::{OfPhone, Phone, Recording};
use crate::setup::{PluginState, machine};

const LOOK_AGAIN: Duration = Duration::from_secs(8);
const TICK: Duration = Duration::from_millis(100);

enum Known {
    /// The plugin isn't here, or is off.
    NotAdded,
    Failed(SharedString),
    Here(CaptureState),
}

pub struct Devices {
    models: Models,
    recording: Entity<Recording>,
    known: Option<Known>,
    /// Of the open project, so it isn't remembered.
    flow: Option<String>,
    app: Entity<InputState>,
    shows_options: bool,
    /// The device something is asked of now, and what.
    waits: Option<(String, &'static str)>,
    is_added: bool,
    looking: Option<Task<()>>,
    ticking: Option<Task<()>>,
}

impl Devices {
    pub fn new(
        models: Models,
        recording: &Entity<Recording>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&models.desk, |this, _, cx| this.follow_the_section(cx))
            .detach();
        cx.observe(&machine(cx), |this, _, cx| this.follow_the_plugin(cx))
            .detach();
        cx.observe(recording, |_, _, cx| cx.notify()).detach();
        let kept = recording.read(cx).choice().phone.app.clone();
        let app = cx.new(|cx| {
            let field = InputState::new(window, cx).placeholder("com.example.app");
            field.default_value(kept)
        });
        cx.subscribe(&app, |this, app, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let app = app.read(cx).value().trim().to_string();
                this.change(|phone| phone.app = app, cx);
            }
        })
        .detach();
        Self {
            models,
            recording: recording.clone(),
            known: None,
            flow: None,
            app,
            shows_options: false,
            waits: None,
            is_added: false,
            looking: None,
            ticking: None,
        }
    }

    fn is_shown(&self, cx: &Context<Self>) -> bool {
        self.models.desk.read(cx).section == Section::Record
    }

    fn follow_the_section(&mut self, cx: &mut Context<Self>) {
        if !self.is_shown(cx) {
            self.looking = None;
        } else if self.looking.is_none() {
            self.look(cx);
        }
    }

    fn follow_the_plugin(&mut self, cx: &mut Context<Self>) {
        let state = machine(cx).read(cx).state().clone();
        let mut plugins = state.plugins.iter();
        let is_added = plugins.any(|it| it.id == ARGENT_PLUGIN && it.state == PluginState::On);
        if is_added != self.is_added {
            self.is_added = is_added;
            if self.is_shown(cx) {
                self.look(cx);
            }
        }
    }

    /// Now, and again and again while there is something to look for.
    fn look(&mut self, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        self.looking = Some(cx.spawn(async move |this, cx| {
            loop {
                let state = call::<CaptureDevices>(&client, Nothing {}).await;
                let known = match state {
                    Ok(state) => Known::Here(state),
                    Err(refusal) if refusal.reason == NO_ARGENT => Known::NotAdded,
                    Err(refusal) => Known::Failed(refusal.message.into()),
                };
                let is_over = matches!(known, Known::NotAdded);
                let taken = this.update(cx, |this, cx| {
                    this.known = Some(known);
                    this.tick(cx);
                    cx.notify();
                });
                if taken.is_err() || is_over {
                    return;
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    /// Moves the clock of a recording for as long as there is one.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let is_recorded = self.here().is_some_and(|state| !state.recording.is_empty());
        if !is_recorded {
            self.ticking = None;
        } else if self.ticking.is_none() {
            self.ticking = Some(cx.spawn(async move |this, cx| {
                while this.update(cx, |_, cx| cx.notify()).is_ok() {
                    cx.background_executor().timer(TICK).await;
                }
            }));
        }
    }

    fn here(&self) -> Option<&CaptureState> {
        match &self.known {
            Some(Known::Here(state)) => Some(state),
            _ => None,
        }
    }

    fn wanted<'a>(&self, cx: &'a Context<Self>) -> &'a OfPhone {
        &self.recording.read(cx).choice().phone
    }

    fn change(&self, change: impl FnOnce(&mut OfPhone), cx: &mut Context<Self>) {
        self.recording.update(cx, |recording, cx| {
            recording.change(|choice| change(&mut choice.phone), cx);
        });
    }

    fn choose(&self, device: Option<Phone>, cx: &mut Context<Self>) {
        self.change(|phone| phone.chosen = device, cx);
    }

    /// The chosen one, else one that is recorded now, so that it can be stopped.
    fn phone(&self, cx: &Context<Self>) -> Option<Phone> {
        let recorded = || {
            let state = self.here()?;
            let recorded = state.recording.first()?;
            let mut devices = state.devices.iter();
            devices.find(|it| it.id == recorded.device).map(phone_of)
        };
        self.wanted(cx).chosen.clone().or_else(recorded)
    }

    fn device(&self, id: &str) -> Option<&CaptureDevice> {
        let mut devices = self.here()?.devices.iter();
        devices.find(|device| device.id == id)
    }

    fn recorded(&self, id: &str) -> Option<&DeviceRecording> {
        let mut recording = self.here()?.recording.iter();
        recording.find(|it| it.device == id)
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
        self.waits = Some((device.clone(), doing));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                this.waits = None;
                this.forget_recording(&device);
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
        let choose =
            |this: &mut Self, booted: BootedDevice, _: &mut Window, cx: &mut Context<Self>| {
                let phone = Phone {
                    id: booted.device,
                    name: booted.name,
                };
                this.choose(Some(phone), cx);
            };
        self.ask(device, "Starting", answer, choose, window, cx);
    }

    fn record(&mut self, device: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        let wanted = self.wanted(cx).clone();
        let bundle_id = (!wanted.app.is_empty()).then_some(wanted.app);
        if let Some(flow) = self.flow.clone() {
            let asked = RecordFlow {
                device: device.clone(),
                flow: flow.clone(),
                show_touches: Some(wanted.shows_touches),
                orientation: wanted.held,
                bundle_id,
            };
            let answer = call::<CaptureRecord>(&client, asked);
            let now = Timestamp::now().to_string();
            self.note(device.clone(), now, Some(flow), cx);
            self.ask(device, "Playing the flow", answer, Self::saved, window, cx);
            return;
        }
        let options = CaptureOptions {
            show_touches: Some(wanted.shows_touches),
            trim_static: Some(wanted.cuts_still_parts),
            max_seconds: Some(wanted.seconds),
            orientation: wanted.held,
            bundle_id,
        };
        let asked = StartCapture {
            device: device.clone(),
            options: Some(options),
        };
        let answer = call::<CaptureStart>(&client, asked);
        let started =
            |this: &mut Self, started: CaptureStarted, _: &mut Window, cx: &mut Context<Self>| {
                this.note(started.device, started.started_at, None, cx);
            };
        self.ask(device, "Starting", answer, started, window, cx);
    }

    fn stop(&mut self, device: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.models.session.read(cx).client.clone();
        let which = WhichDevice {
            device: device.clone(),
        };
        let answer = call::<CaptureStop>(&client, which);
        self.ask(device, "Saving", answer, Self::saved, window, cx);
    }

    fn forget_recording(&mut self, device: &str) {
        if let Some(Known::Here(state)) = &mut self.known {
            state.recording.retain(|it| it.device != device);
        }
    }

    /// Something is recorded from now on. The next look says the same.
    fn note(
        &mut self,
        device: String,
        started_at: String,
        flow: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(Known::Here(state)) = &mut self.known {
            state.recording.push(DeviceRecording {
                device,
                started_at,
                flow,
            });
        }
        self.tick(cx);
    }

    fn saved(&mut self, take: SavedTake, window: &mut Window, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let show = move |window: &mut Window, cx: &mut gpui::App| {
            show_media(take.media_id.clone(), &models, window, cx);
        };
        let toast = Toast::new(format!("{} is in Media.", take.name));
        Popups::toast(toast.action("Show", std::rc::Rc::new(show)), window, cx);
    }
}

fn phone_of(device: &CaptureDevice) -> Phone {
    Phone {
        id: device.id.clone(),
        name: device.name.clone(),
    }
}
