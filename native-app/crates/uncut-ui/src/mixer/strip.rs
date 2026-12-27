use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, ElementId, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, point, px, size,
};
use uncut_model::{Id, ModuleUse, Track};

use super::panel::{PANEL, SlotPanel};
use super::{Source, Strips, sounds};
use crate::assets::Icon;
use crate::desk::Models;
use crate::number::{decibels, percent};
use crate::parts::{
    Button, Change, Entry, Fader, Item, Look as _, NumberField, Popups, Press, Slider, level_y,
    ring, words,
};
use crate::theme::{self, Type};
use crate::timeline::board::{Board, Lane};
use crate::timeline::plan::{
    self, Added, Planned, Slot, Switch, VOLUMES, add_to_track, ducks_under, on_track,
    set_ducks_under, set_pan, set_track_volume,
};
use crate::values::effects::{COMPRESS, DENOISE, DUCK, EQUALISER, VOICE};
use crate::values::{Keep, apply, change};

const WIDTH: f32 = 180.0;
const METER: f32 = 10.0;
pub const SCALE: f32 = 22.0;

pub fn volume_words(db: f64) -> SharedString {
    match db <= VOLUMES.0 {
        true => "\u{2212}∞ dB".into(),
        false => decibels(db).into(),
    }
}

/// "Centre", "30 % left".
fn pan_words(pan: f64) -> String {
    let part = percent(pan.abs());
    match pan {
        pan if pan < 0.0 => format!("{part} left"),
        pan if pan > 0.0 => format!("{part} right"),
        _ => "Centre".to_string(),
    }
}

/// The numbers beside a fader and its meter.
pub fn scale() -> impl IntoElement {
    let marks = [
        (12.0, "12"),
        (0.0, "0"),
        (-12.0, "12"),
        (-24.0, "24"),
        (-60.0, "∞"),
    ];
    let marks = marks.map(|(db, mark)| {
        let line = theme::TINY.1;
        let place = gpui::Bounds::new(
            gpui::point(px(0.0), px(0.0)),
            gpui::size(px(1.0), px(1000.0)),
        );
        let part = level_y(place, db) / px(1000.0);
        words(mark, Type(10.0, line), theme::TEXT_3)
            .figures()
            .absolute()
            .top(gpui::relative(part))
            .mt(px(-line / 2.0))
            .right_0()
    });
    div()
        .relative()
        .flex_none()
        .w(px(SCALE - 6.0))
        .mr(px(6.0))
        .h_full()
        .children(marks)
}

/// The frame of a strip: its name, what stands beside the fader, and what is under both.
pub fn column(
    id: impl Into<ElementId>,
    name: SharedString,
    title: impl IntoElement,
    beside: AnyElement,
    fader: AnyElement,
    under: AnyElement,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(name)
        .flex_none()
        .h_full()
        .px(px(12.0))
        .pt(px(8.0))
        .pb(px(8.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(title)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .justify_between()
                .child(beside)
                .child(fader),
        )
        .child(under)
}

pub fn with_track(
    models: &Models,
    track: &Id,
    keep: Keep,
    planned: impl FnOnce(&Track) -> Planned,
    window: &mut Window,
    cx: &mut App,
) {
    let planned = |board: &Board, _: f64| planned(plan::track(board, track)?);
    apply(models, keep, planned, window, cx);
}

fn slides(
    models: &Models,
    track: &Track,
    planned: fn(&Board, &str, f64) -> Planned,
) -> impl Fn(Change, &mut Window, &mut App) + 'static {
    let (models, id) = (models.clone(), track.id.clone());
    move |to, window, cx| {
        let planned = |board: &Board, now: f64, _: f64| planned(board, &id, now);
        change(&models, to, planned, window, cx);
    }
}

fn slot_name(used: &ModuleUse, index: usize) -> Slot {
    Slot {
        index,
        module: used.module.clone(),
    }
}

/// One effect of a chain. A press opens its settings.
fn slot_row(models: &Models, track: &Track, index: usize, used: &ModuleUse) -> AnyElement {
    let slot = slot_name(used, index);
    let is_off = used.bypass == Some(true);
    let name = SharedString::from(slot.name().to_string());
    let state = if is_off { ", off" } else { "" };
    let (models, id) = (models.clone(), track.id.clone());
    opening(
        SharedString::from(format!("{} slot {index}", track.id)),
        name.clone(),
        format!("{name} on {}{state}", track.name),
        is_off,
        move |press, window, cx| {
            let slot = slot.clone();
            let panel = cx.new(|cx| SlotPanel::new(models.clone(), id.clone(), slot, cx));
            Popups::panel_beside(strip_of(press, WIDTH), PANEL, panel.into(), window, cx);
        },
    )
}

/// How far a row that opens a panel is from the edge of its strip.
const INSET: f32 = 12.0;

/// The strip a pressed row is in.
pub fn strip_of(press: &Press, width: f32) -> Bounds<Pixels> {
    let row = press.bounds;
    let corner = point(row.left() - px(INSET), row.top());
    Bounds::new(corner, size(px(width), row.size.height))
}

/// A quiet row that opens a panel beside its strip.
pub fn opening(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    name: impl Into<SharedString>,
    is_off: bool,
    open: impl Fn(&Press, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let place = std::rc::Rc::new(std::cell::Cell::new(gpui::Bounds::default()));
    let placed = place.clone();
    let measure = gpui::canvas(move |bounds, _, _| placed.set(bounds), |_, _, _, _| ());
    let ink = if is_off {
        theme::DISABLED
    } else {
        theme::TEXT_2
    };
    let dot = if is_off {
        theme::DISABLED
    } else {
        theme::ACCENT
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(name)
        .tab_index(0)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .h(px(22.0))
        .px(px(6.0))
        .mx(px(-6.0))
        .rounded(theme::RADIUS_CONTROL)
        .cursor_pointer()
        .hover(|style| style.bg(theme::HOVER))
        .focus_visible(ring)
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_: &ClickEvent, window, cx| {
            cx.stop_propagation();
            let bounds = place.get();
            open(&Press { bounds }, window, cx);
        })
        .child(measure.absolute().inset_0())
        .child(div().flex_none().size(px(5.0)).rounded_full().bg(dot))
        .child(words(label, theme::SMALL, ink).min_w_0().truncate())
        .into_any_element()
}

/// What can be added to a track.
fn offers(models: &Models, board: &Board, track: &Track) -> Vec<Entry> {
    let add = |name: &'static str, added: Added| {
        let (models, id) = (models.clone(), track.id.clone());
        Entry::from(Item::new(name, move |window, cx| {
            let planned = |track: &Track| Ok(add_to_track(track, added));
            with_track(&models, &id, Keep::Edit, planned, window, cx);
        }))
    };
    let other = first_other(board, track);
    let is_ducked = on_track(track).iter().any(|it| it.module == DUCK);
    let reason = match (is_ducked, &other) {
        (true, _) => Some("This track has it already"),
        (_, None) => Some("There is no other sound to duck under"),
        _ => None,
    };
    let (models, id) = (models.clone(), track.id.clone());
    let duck = Item::new("Ducking", move |window, cx| {
        let Some(other) = other.clone() else { return };
        let planned = |track: &Track| Ok(set_ducks_under(track, vec![other]));
        with_track(&models, &id, Keep::Edit, planned, window, cx);
    });
    vec![
        add("EQ", Added::One(&EQUALISER)),
        add("Compressor", Added::One(&COMPRESS)),
        add("Voice", Added::One(&VOICE)),
        add("Denoise", Added::One(&DENOISE)),
        duck.disabled(reason).into(),
        Entry::Line,
        add("Voice preset, EQ and compressor", Added::VoicePreset),
    ]
}

/// Speech is what music mostly goes down under, so a voice track is the first choice.
fn first_other(board: &Board, track: &Track) -> Option<Id> {
    let others = || {
        let lanes = board.lanes.iter().filter(|lane| sounds(lane));
        lanes.filter(|lane| lane.track.id != track.id)
    };
    let is_voice = |lane: &&Lane| {
        let name = lane.track.name.to_lowercase();
        ["voice", "speech", "talk"]
            .iter()
            .any(|it| name.contains(it))
    };
    let chosen = others().find(is_voice).or_else(|| others().next());
    chosen.map(|lane| lane.track.id.clone())
}

impl Strips {
    pub(super) fn strip(&self, board: &Board, lane: &Lane) -> impl IntoElement + use<> {
        let track = &lane.track;
        let title = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .h(px(20.0))
            .child(words(lane.number.clone(), theme::SMALL, theme::TEXT_3).figures())
            .child(
                words(track.name.clone(), theme::BODY, theme::TEXT)
                    .font_weight(theme::MEDIUM)
                    .min_w_0()
                    .truncate(),
            );
        let mixer = track.mixer.as_ref();
        let db = mixer.and_then(|it| it.gain_db).unwrap_or(0.0);
        let fader = div()
            .flex()
            .flex_none()
            .h_full()
            .child(scale())
            .child(Fader::new(
                SharedString::from(format!("{} fader", track.id)),
                format!("Volume of {}", track.name),
                db,
                slides(&self.models, track, set_track_volume),
            ))
            .child(div().w(px(4.0)))
            .child(self.meter(Source::Track(track.id.clone()), METER));
        let is_silent = Switch::Mute.is_on(track);
        let under = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(self.pan(track))
            .child(self.foot(lane, db));
        column(
            SharedString::from(format!("{} strip", track.id)),
            track.name.clone().into(),
            title,
            self.chain(board, track),
            fader
                .when(is_silent, |it| it.opacity(0.5))
                .into_any_element(),
            under.into_any_element(),
        )
        .w(px(WIDTH))
        .border_r_1()
        .border_color(theme::HAIRLINE)
    }

    fn chain(&self, board: &Board, track: &Track) -> AnyElement {
        let slots = on_track(track).iter().enumerate();
        let slots: Vec<AnyElement> = slots
            .map(|(index, used)| match used.module == DUCK {
                true => self.duck_row(board, track, index, used),
                false => slot_row(&self.models, track, index, used),
            })
            .collect();
        let offers_of = (self.models.clone(), track.id.clone());
        let add = Button::quiet(SharedString::from(format!("{} add", track.id)), "Effect")
            .named(format!("Add an effect to {}", track.name))
            .with_icon(Icon::Plus)
            .size(theme::SMALL)
            .colour(theme::TEXT_3)
            .height(22.0)
            .padding(6.0)
            .on_press(move |press, window, cx| {
                let (models, id) = &offers_of;
                let Some(board) = models.session.read(cx).kept_board() else {
                    return;
                };
                if let Ok(track) = plan::track(&board, id) {
                    let entries = offers(models, &board, track);
                    Popups::menu_above(press, entries, window, cx);
                }
            });
        div()
            .id(SharedString::from(format!("{} chain", track.id)))
            .flex_1()
            .min_w_0()
            .h_full()
            .ml(px(-6.0))
            .pl(px(6.0))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_start()
            .children(slots)
            .child(div().ml(px(-6.0)).child(add))
            .into_any_element()
    }

    fn duck_row(&self, board: &Board, track: &Track, index: usize, used: &ModuleUse) -> AnyElement {
        let under = ducks_under(track);
        let names = under.iter().filter_map(|id| plan::track(board, id).ok());
        let names: Vec<&str> = names.map(|it| it.name.as_str()).collect();
        let name = match names.is_empty() {
            true => "Ducking under nothing".to_string(),
            false => format!("Ducking under {}", names.join(" and ")),
        };
        let is_off = used.bypass == Some(true);
        let slot = slot_name(used, index);
        let (models, id) = (self.models.clone(), track.id.clone());
        opening(
            SharedString::from(format!("{} slot {index}", track.id)),
            "Ducking",
            format!(
                "{name}, on {}{}",
                track.name,
                if is_off { ", off" } else { "" }
            ),
            is_off,
            move |press, window, cx| {
                let slot = slot.clone();
                let panel = cx.new(|cx| SlotPanel::new(models.clone(), id.clone(), slot, cx));
                Popups::panel_beside(strip_of(press, WIDTH), PANEL, panel.into(), window, cx);
            },
        )
    }

    fn pan(&self, track: &Track) -> impl IntoElement + use<> {
        let mixer = track.mixer.as_ref();
        let pan = mixer.and_then(|it| it.pan).unwrap_or(0.0);
        let short = match pan {
            pan if pan < 0.0 => format!("L {}", (pan * -100.0).round()),
            pan if pan > 0.0 => format!("R {}", (pan * 100.0).round()),
            _ => "C".to_string(),
        };
        let slider = Slider::new(
            SharedString::from(format!("{} pan", track.id)),
            format!("Pan of {}", track.name),
            (-1.0, 1.0),
            pan,
            slides(&self.models, track, set_pan),
        )
        .step(0.01)
        .default_value(0.0)
        .shown(pan_words(pan));
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(slider)
            .child(
                words(short, theme::SMALL, theme::TEXT_2)
                    .figures()
                    .w(px(34.0))
                    .text_right(),
            )
    }

    fn foot(&self, lane: &Lane, db: f64) -> impl IntoElement + use<> {
        let track = &lane.track;
        let toggle = |switch: Switch, icon: Icon, does: &str, undoes: &str| {
            let on = switch.is_on(track);
            let verb = if on { undoes } else { does };
            let name = format!("{verb} {}", track.name);
            let (models, id) = (self.models.clone(), track.id.clone());
            Button::icon(
                SharedString::from(format!("{} {does}", track.id)),
                icon,
                name,
            )
            .selected(on)
            .height(theme::DENSE)
            .on_press(move |_, window, cx| {
                let planned = |board: &Board, _: f64| plan::flip(board, &id, switch);
                apply(&models, Keep::Edit, planned, window, cx);
            })
        };
        let is_muted = Switch::Mute.is_on(track);
        let heard = if is_muted { Icon::Muted } else { Icon::Heard };
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(volume_field(
                SharedString::from(format!("{} volume", track.id)),
                format!("Volume of {}", track.name),
                db,
                slides(&self.models, track, set_track_volume),
            ))
            .child(
                div()
                    .flex()
                    .gap(px(2.0))
                    .child(toggle(Switch::Mute, heard, "Mute", "Unmute"))
                    .child(toggle(Switch::Solo, Icon::Solo, "Solo", "End solo of")),
            )
    }
}

pub fn volume_field(
    id: SharedString,
    name: String,
    db: f64,
    on_change: impl Fn(Change, &mut Window, &mut App) + 'static,
) -> NumberField {
    NumberField::new(id, name, db, volume_words(db), on_change)
        .without_label()
        .step(0.5)
        .range(VOLUMES.0, VOLUMES.1)
        .default_value(0.0)
        .width(64.0)
}
