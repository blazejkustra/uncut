//! The small recorder that floats above every app, and the count down over what is recorded.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, DisplayId, Entity,
    InteractiveElement as _, IntoElement, MouseButton, ParentElement as _, Pixels, Render, Result,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, div, point, px, size,
};
use uncut_media::capture::{Source, SourceKind};

use super::{clock, shortened, waiting_for};
use crate::app::{is_driven, view_of};
use crate::assets::Icon;
use crate::parts::{Button, Look as _, words};
use crate::recording::{BarPlace, Phase, Recording};
use crate::shell::window_tabs::keep_apart;
use crate::theme;

const BAR: (f32, f32) = (288.0, 44.0);
const COUNT: f32 = 132.0;
/// Between the bar and the lower edge of the screen.
const FOOT: f32 = 96.0;

/// Its window, and the number macOS has for it.
type Opening = Task<Result<(AnyWindowHandle, Option<u32>)>>;

/// The middle of something on one of the screens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    screen: Option<u32>,
    x: f32,
    y: f32,
}

fn screen_number(source: &Source) -> Option<u32> {
    source.id.strip_prefix("screen:")?.parse().ok()
}

pub fn where_is(source: &Source, sources: &[Source]) -> Spot {
    let [left, top, width, height] = source.place;
    let (x, y) = (left + width / 2.0, top + height / 2.0);
    let holds = |screen: &&Source| {
        let [left, top, width, height] = screen.place;
        let is_inside = (left..left + width).contains(&x) && (top..top + height).contains(&y);
        screen.kind == SourceKind::Screen && is_inside
    };
    let screen = sources.iter().find(holds);
    let [left, top, ..] = screen.map_or([0.0; 4], |screen| screen.place);
    Spot {
        screen: screen.and_then(screen_number),
        x: (x - left) as f32,
        y: (y - top) as f32,
    }
}

fn floating(
    bounds: Bounds<Pixels>,
    screen: Option<DisplayId>,
    takes_drags: bool,
    cx: &App,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: screen,
        titlebar: None,
        kind: WindowKind::PopUp,
        focus: false,
        show: !is_driven(cx),
        is_movable: takes_drags,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_owns_titlebar_drag: true,
        inactive_frame_interval: None,
        ..WindowOptions::default()
    }
}

fn number_of(window: &Window, recording: &Entity<Recording>, cx: &App) -> Option<u32> {
    let host = recording.read(cx).host();
    host.window_number(view_of(window)?)
}

fn opened<V: Render>(
    opening: Task<Result<(AnyWindowHandle, Entity<V>)>>,
    recording: &Entity<Recording>,
    cx: &mut App,
) -> Opening {
    let recording = recording.clone();
    cx.spawn(async move |cx| {
        let (window, _) = opening.await?;
        let number = window.update(cx, |_, window, cx| number_of(window, &recording, cx))?;
        Ok((window, number))
    })
}

pub fn open_count(recording: &Entity<Recording>, spot: Spot, cx: &mut App) -> Opening {
    let corner = point(px(spot.x - COUNT / 2.0), px(spot.y - COUNT / 2.0));
    let bounds = Bounds::new(corner, size(px(COUNT), px(COUNT)));
    let screen = spot.screen.map(|screen| DisplayId::new(screen.into()));
    let shown = recording.clone();
    let options = floating(bounds, screen, false, cx);
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        keep_apart(window, cx);
        cx.new(|cx| {
            cx.observe(&shown, |_, _, cx| cx.notify()).detach();
            Count(shown)
        })
    });
    opened(opening, recording, cx)
}

pub fn open_bar(
    recording: &Entity<Recording>,
    place: Option<BarPlace>,
    home: &Window,
    cx: &mut App,
) -> Opening {
    let displays = cx.displays();
    let is_there = |place: &BarPlace| {
        let screen = displays
            .iter()
            .find(|it| u64::from(it.id()) == u64::from(place.screen));
        screen.is_some_and(|screen| {
            let middle = point(px(place.x + BAR.0 / 2.0), px(place.y + BAR.1 / 2.0));
            screen.bounds().contains(&middle)
        })
    };
    let kept = place.filter(is_there);
    let kept = kept.map(|it| {
        (
            Some(DisplayId::new(it.screen.into())),
            point(px(it.x), px(it.y)),
        )
    });
    let (screen, corner) = kept.unwrap_or_else(|| {
        let screen = home.display(cx).or_else(|| cx.primary_display());
        let whole = screen
            .as_ref()
            .map(|it| it.visible_bounds())
            .unwrap_or_default();
        let x = whole.center().x - px(BAR.0 / 2.0);
        (
            screen.map(|it| it.id()),
            point(x, whole.bottom() - px(FOOT)),
        )
    });
    let bounds = Bounds::new(corner, size(px(BAR.0), px(BAR.1)));
    let shown = recording.clone();
    let options = floating(bounds, screen, true, cx);
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        keep_apart(window, cx);
        let bar = cx.new(|cx| {
            cx.observe(&shown, |_, _, cx| cx.notify()).detach();
            cx.observe_window_bounds(window, Bar::keep_place).detach();
            Bar { recording: shown }
        });
        #[cfg(feature = "driver")]
        if let Some(view) = view_of(window) {
            crate::driver::add_recorder(&bar, view, window, cx);
            if is_driven(cx) {
                let host = crate::app::host_of_app(cx);
                window.defer(cx, move |_, _| host.show_without_focus(view));
            }
        }
        bar
    });
    opened(opening, recording, cx)
}

struct Count(Entity<Recording>);

impl Render for Count {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let left = match self.0.read(cx).phase() {
            Phase::Countdown(left) => left.to_string(),
            _ => String::new(),
        };
        div()
            .id("count")
            .role(Role::Timer)
            .aria_label(left.clone())
            .size_full()
            .rounded_full()
            .bg(theme::faded(0x0a0a0a, 0.78))
            .flex()
            .items_center()
            .justify_center()
            .font_family(theme::FONT)
            .text_size(px(64.0))
            .line_height(px(72.0))
            .font_weight(theme::SEMIBOLD)
            .text_color(theme::TEXT)
            .child(left)
    }
}

pub struct Bar {
    recording: Entity<Recording>,
}

impl Bar {
    fn keep_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(screen) = window.display(cx) else {
            return;
        };
        let Ok(screen) = u32::try_from(u64::from(screen.id())) else {
            return;
        };
        let corner = window.bounds().origin;
        let place = BarPlace {
            screen,
            x: corner.x.into(),
            y: corner.y.into(),
        };
        self.recording
            .update(cx, |recording, cx| recording.keep_bar_place(place, cx));
    }

    #[cfg(feature = "driver")]
    pub fn state(&self, cx: &App) -> serde_json::Value {
        let recording = self.recording.read(cx);
        serde_json::json!({
            "recorder": format!("{:?}", recording.phase()),
            "seconds": recording.seconds(),
            "volume": recording.volume(cx),
        })
    }
}

fn dot(phase: Phase) -> impl IntoElement {
    let colour = match phase {
        Phase::Recording => theme::ERROR,
        _ => theme::TEXT_3,
    };
    div().size(px(10.0)).flex_none().rounded_full().bg(colour)
}

impl Render for Bar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let recording = self.recording.read(cx);
        let phase = recording.phase();
        let says: SharedString = match phase {
            Phase::Asking | Phase::Idle => "Wait".into(),
            Phase::Countdown(left) => format!("In {left}").into(),
            Phase::Waiting(_) => waiting_for(recording).into(),
            Phase::Saving => "Saving".into(),
            Phase::Recording | Phase::Paused => clock(recording.seconds()).into(),
        };
        let is_waiting = matches!(phase, Phase::Waiting(_));
        let name = (!is_waiting).then(|| shortened(&recording.subject(), 18));
        let runs = matches!(phase, Phase::Recording | Phase::Paused);
        let not_yet = (!runs).then_some("The recording hasn't begun");
        let ends = (phase == Phase::Saving).then_some("The take is saved now");
        let (hold, hold_name) = match phase {
            Phase::Paused => (Icon::Play, "Go on"),
            _ => (Icon::Pause, "Pause"),
        };
        let press = |act: fn(&mut Recording, &mut Context<Recording>)| {
            let model = self.recording.clone();
            move |_: &crate::parts::Press, _: &mut Window, cx: &mut App| model.update(cx, act)
        };
        let size = if is_waiting {
            theme::SMALL
        } else {
            theme::BODY
        };
        let time = words(says.clone(), size, theme::TEXT)
            .figures()
            .font_weight(theme::MEDIUM)
            .when(is_waiting, |it| it.flex_1().min_w_0().whitespace_normal())
            .id("recorder-time")
            .role(Role::Timer)
            .aria_label(says);
        let hold = Button::icon("hold-recording", hold, hold_name)
            .disabled(not_yet)
            .on_press(press(Recording::toggle_pause));
        let end = Button::icon("end-recording", Icon::Stop, "Stop and keep it")
            .colour(theme::ERROR)
            .disabled(not_yet)
            .on_press(press(Recording::stop));
        div()
            .id("recorder")
            .role(Role::Toolbar)
            .aria_label("Recorder")
            .size_full()
            .pl(px(14.0))
            .pr(px(8.0))
            .rounded(theme::RADIUS_SHEET)
            .bg(theme::POPOVER)
            .border_1()
            .border_color(theme::BORDER_STRONG)
            .font_family(theme::FONT)
            .flex()
            .items_center()
            .gap(px(8.0))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
            .child(dot(phase))
            .child(time)
            .children(name.map(|name| {
                words(name, theme::SMALL, theme::TEXT_3)
                    .flex_1()
                    .min_w_0()
                    .truncate()
            }))
            .when(!is_waiting, |it| it.child(hold).child(end))
            .child(
                Button::icon("cancel-recording", Icon::Close, "Cancel, keep nothing")
                    .disabled(ends)
                    .on_press(press(Recording::cancel)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str, kind: SourceKind, place: [f64; 4]) -> Source {
        Source {
            id: id.into(),
            kind,
            name: id.into(),
            app: None,
            place,
        }
    }

    #[test]
    fn the_count_down_stands_over_a_window_on_the_second_screen() {
        let first = source("screen:1", SourceKind::Screen, [0.0, 0.0, 1440.0, 900.0]);
        let second = source(
            "screen:7",
            SourceKind::Screen,
            [1440.0, -200.0, 1920.0, 1080.0],
        );
        let window = source(
            "window:3",
            SourceKind::Window,
            [1540.0, -100.0, 400.0, 300.0],
        );
        let sources = [first, second, window.clone()];
        let spot = where_is(&window, &sources);
        assert_eq!(
            spot,
            Spot {
                screen: Some(7),
                x: 300.0,
                y: 250.0
            }
        );
    }
}
