//! One row for the device, and what can be done with it once one is chosen.

use gpui::{
    AnyElement, App, ClipboardItem, Context, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Window, div, px,
};
use jiff::Timestamp;
use uncut_protocol::{ARGENT_INSTALL, CaptureState, DeviceRecording, Orientation};

use super::list;
use super::{Devices, Known};
use crate::assets::Icon;
use crate::parts::{
    Button, Entry, Item, Look as _, Notice, Popups, Press, Select, Switch, TextField, Toast, words,
};
use crate::recording::{OfPhone, Phone};
use crate::settings::find_in_settings;
use crate::shell::record::{beside, clock, row, rows, shortened};
use crate::theme;

const NAME: &str = "Simulator or phone";
/// More of them are in a list with a search.
const SEEN_AT_ONCE: usize = 8;
const LENGTHS: [(f64, &str); 6] = [
    (15.0, "15 seconds"),
    (30.0, "30 seconds"),
    (60.0, "1 minute"),
    (120.0, "2 minutes"),
    (300.0, "5 minutes"),
    (600.0, "10 minutes"),
];
const HELD: [(Option<Orientation>, &str); 5] = [
    (None, "As it is"),
    (Some(Orientation::Portrait), "Upright"),
    (Some(Orientation::LandscapeLeft), "On its left side"),
    (Some(Orientation::LandscapeRight), "On its right side"),
    (Some(Orientation::PortraitUpsideDown), "Upside down"),
];

impl Render for Devices {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.known {
            None => None,
            Some(Known::NotAdded) => Some(offer()),
            Some(Known::Failed(problem)) => {
                Some(Notice::new("devices-problem", problem.clone()).into_any_element())
            }
            Some(Known::Here(state)) => Some(self.here_now(&state.clone(), cx)),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .children(content.map(|content| {
                let line = div().h(px(1.0)).flex_none().bg(theme::HAIRLINE);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(line)
                    .child(content)
            }))
    }
}

/// All there is to see of Argent for those who haven't added it.
fn offer() -> AnyElement {
    let add = Button::quiet("add-argent", "Record a simulator or phone")
        .colour(theme::TEXT_3)
        .size(theme::SMALL)
        .height(theme::DENSE)
        .on_press(|_, _, cx| find_in_settings("Argent", cx));
    div().ml(px(-8.0)).flex().child(add).into_any_element()
}

impl Devices {
    fn here_now(&self, state: &CaptureState, cx: &mut Context<Self>) -> AnyElement {
        let phone = self.phone(cx);
        let choice = self.choice(state, phone.as_ref(), cx);
        let problem = state.problem.clone();
        let problem = problem.map(|it| Notice::new("devices-problem", it));
        let missing = (!state.installed).then(missing);
        let phone = phone.filter(|_| state.installed && state.problem.is_none());
        let chosen = phone.map(|phone| self.chosen(&phone, &state.flows, cx));
        rows()
            .child(row(NAME, choice))
            .children(problem)
            .children(missing)
            .children(chosen)
            .into_any_element()
    }

    fn choice(&self, state: &CaptureState, phone: Option<&Phone>, cx: &Context<Self>) -> Button {
        let offered = state.devices.iter();
        let offered = offered.filter(|it| it.recordable || it.bootable);
        let offered: Vec<Offered> = offered.map(Offered::of).collect();
        let shown = phone.map_or("Off", |phone| &phone.name).to_string();
        let obstacle = if !state.installed {
            Some("Argent isn't on this Mac yet")
        } else if self.waits.is_some() {
            Some("The device is busy")
        } else if offered.is_empty() && phone.is_none() {
            Some("No simulator or phone was found")
        } else {
            None
        };
        let view = cx.entity();
        let now = phone.map(|phone| phone.id.clone());
        let open = move |press: &Press, window: &mut Window, cx: &mut App| {
            let pick = {
                let view = view.clone();
                move |phone: Option<Phone>, _: &mut Window, cx: &mut App| {
                    view.update(cx, |this, cx| this.choose(phone, cx));
                }
            };
            if offered.len() > SEEN_AT_ONCE {
                return list::open(press, offered.clone(), now.clone(), pick, window, cx);
            }
            let off = Item::new("Off", {
                let pick = pick.clone();
                move |window, cx| pick(None, window, cx)
            });
            let off = Entry::from(off.checked(now.is_none()));
            let others = offered.iter().map(|it| {
                let (pick, phone) = (pick.clone(), it.phone.clone());
                let item = Item::new(it.label(), move |window, cx| {
                    pick(Some(phone.clone()), window, cx);
                });
                Entry::from(item.checked(now.as_ref() == Some(&it.phone.id)))
            });
            let entries = std::iter::once(off).chain(others).collect();
            Popups::menu_under_right(press, entries, window, cx);
        };
        Button::quiet("record-phone", shortened(&shown, 26))
            .named(format!("{NAME}, {shown}"))
            .size(theme::SMALL)
            .filled()
            .height(theme::DENSE)
            .narrows()
            .chevron()
            .disabled(obstacle)
            .on_press(open)
    }

    fn chosen(&self, phone: &Phone, flows: &[String], cx: &mut Context<Self>) -> AnyElement {
        let waits = self.waits.as_ref().filter(|(id, _)| *id == phone.id);
        let doing = waits.map(|(_, doing)| *doing);
        if let Some(recorded) = self.recorded(&phone.id) {
            return self.running(phone, recorded, doing, cx);
        }
        let id = phone.id.clone();
        match self.device(&phone.id) {
            None => {
                let text = "It isn't connected now.";
                words(text, theme::SMALL, theme::TEXT_3).into_any_element()
            }
            Some(device) if !device.recordable => {
                let label = match doing {
                    Some(_) => "Turning it on".to_string(),
                    None => format!("Turn on {}", shortened(&phone.name, 20)),
                };
                let turn_on = Button::secondary("boot-device", label)
                    .disabled(doing)
                    .on_press(cx.listener(move |this, _, window, cx| {
                        this.boot(id.clone(), window, cx);
                    }));
                div().flex().child(turn_on).into_any_element()
            }
            Some(_) => self.ready(phone, doing, flows, cx),
        }
    }

    fn running(
        &self,
        phone: &Phone,
        recorded: &DeviceRecording,
        doing: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let time = clock(since(&recorded.started_at));
        if let Some(flow) = &recorded.flow {
            let text = format!("Playing {flow}, {time}");
            return words(text, theme::BODY, theme::TEXT_2)
                .figures()
                .truncate()
                .into_any_element();
        }
        let id = phone.id.clone();
        let stop = Button::primary("stop-device", "Stop")
            .named(format!("Stop {}", phone.name))
            .disabled(doing)
            .on_press(cx.listener(move |this, _, window, cx| {
                this.stop(id.clone(), window, cx);
            }));
        beside(stop, time)
    }

    fn ready(
        &self,
        phone: &Phone,
        doing: Option<&'static str>,
        flows: &[String],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = phone.id.clone();
        let has_project = self.models.session.read(cx).open().is_some();
        let obstacle = doing.or((!has_project).then_some("Open a project first"));
        let label = format!("Record {}", shortened(&phone.name, 20));
        let start = Button::secondary("record-device", label)
            .narrows()
            .disabled(obstacle)
            .on_press(cx.listener(move |this, _, window, cx| {
                this.record(id.clone(), window, cx);
            }));
        let arrow = match self.shows_options {
            true => Icon::ChevronDown,
            false => Icon::ChevronRight,
        };
        let options = Button::quiet("device-options", "Options")
            .with_icon(arrow)
            .icon_size(12.0)
            .colour(theme::TEXT_2)
            .on_press(cx.listener(|this, _, _, cx| {
                this.shows_options = !this.shows_options;
                cx.notify();
            }));
        let both = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(start)
            .child(div().mr(px(-8.0)).child(options));
        let shown = self.shows_options.then(|| self.options(flows, cx));
        rows().child(both).children(shown).into_any_element()
    }

    fn options(&self, flows: &[String], cx: &mut Context<Self>) -> AnyElement {
        let wanted = self.wanted(cx).clone();
        let of_time = self.flow.is_none();
        let length = LENGTHS.iter().position(|(it, _)| *it == wanted.seconds);
        let length = Select::new("most", "Longest", LENGTHS.map(|it| it.1), length, {
            self.setting(cx, |phone, index: usize| phone.seconds = LENGTHS[index].0)
        });
        let held = HELD.iter().position(|(it, _)| *it == wanted.held);
        let held = Select::new("held", "Held", HELD.map(|it| it.1), held, {
            self.setting(cx, |phone, index: usize| phone.held = HELD[index].0)
        });
        let touches = Switch::new("touches", "Show touches", wanted.shows_touches, {
            self.setting(cx, |phone, on| phone.shows_touches = on)
        });
        let still = "Cut parts where nothing moves";
        let cuts = Switch::new("still-parts", still, wanted.cuts_still_parts, {
            self.setting(cx, |phone, on| phone.cuts_still_parts = on)
        });
        let app = TextField::new("App to open first", &self.app);
        let app = div().w(px(150.0)).child(app);
        rows()
            .children((!flows.is_empty()).then(|| self.flow_row(flows, cx)))
            .children(of_time.then(|| row("At most", length)))
            .child(row("How it is held", held))
            .child(row("App to open first", app))
            .child(row("Show touches", touches))
            .children(of_time.then(|| row(still, cuts)))
            .into_any_element()
    }

    fn setting<T: 'static>(
        &self,
        cx: &Context<Self>,
        set: fn(&mut OfPhone, T),
    ) -> impl Fn(T, &mut Window, &mut App) + 'static {
        let view = cx.entity();
        move |value, _, cx| {
            view.update(cx, |this, cx| this.change(|phone| set(phone, value), cx));
        }
    }

    fn flow_row(&self, flows: &[String], cx: &Context<Self>) -> AnyElement {
        let names = std::iter::once("None".to_string()).chain(flows.iter().cloned());
        let names: Vec<String> = names.collect();
        let at = |flow: &String| names.iter().position(|name| name == flow);
        let at = self.flow.as_ref().and_then(at).unwrap_or(0);
        let (view, flows) = (cx.entity(), flows.to_vec());
        let pick = move |index: usize, _: &mut Window, cx: &mut App| {
            view.update(cx, |this, cx| {
                this.flow = index.checked_sub(1).and_then(|at| flows.get(at).cloned());
                cx.notify();
            });
        };
        let select = Select::new("flow", "Flow", names, Some(at), pick);
        row("Replay a flow", select)
    }
}

/// A device as the menu names it.
#[derive(Clone)]
pub(super) struct Offered {
    pub phone: Phone,
    is_off: bool,
}

impl Offered {
    fn of(device: &uncut_protocol::CaptureDevice) -> Self {
        Self {
            phone: super::phone_of(device),
            is_off: !device.recordable,
        }
    }

    pub fn label(&self) -> SharedString {
        match self.is_off {
            true => format!("{}, off", self.phone.name).into(),
            false => self.phone.name.clone().into(),
        }
    }
}

fn since(started_at: &str) -> f64 {
    let started = started_at.parse::<Timestamp>();
    let passed = started.map(|started| Timestamp::now().duration_since(started));
    passed.map_or(0.0, |passed| passed.as_secs_f64().max(0.0))
}

fn missing() -> AnyElement {
    let text = "Argent isn't on this Mac yet. This command installs it:";
    let copy = Button::icon("copy-argent", Icon::Copy, "Copy the command")
        .height(theme::DENSE)
        .on_press(|_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(ARGENT_INSTALL.into()));
            Popups::toast(Toast::new("Copied. Paste it in Terminal."), window, cx);
        });
    let command = words(ARGENT_INSTALL, theme::SMALL, theme::TEXT)
        .code()
        .truncate();
    div()
        .id("argent-missing")
        .role(Role::Note)
        .aria_label(text)
        .flex()
        .flex_col()
        .child(words(text, theme::SMALL, theme::TEXT_2).whitespace_normal())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(command)
                .child(copy),
        )
        .into_any_element()
}
