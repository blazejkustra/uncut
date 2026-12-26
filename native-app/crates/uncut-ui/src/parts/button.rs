use std::cell::Cell;
use std::rc::Rc;

use gpui::accesskit::Toggled;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, Bounds, ClickEvent, CursorStyle, ElementId, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, RenderOnce, Rgba, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, canvas, div, px,
};

use super::{Look as _, Tip, icon, ring, words};
use crate::assets::Icon;
use crate::theme::{self, Type};

/// Where the pressed control lies, for a menu under it.
pub struct Press {
    pub bounds: Bounds<Pixels>,
}

type OnPress = Rc<dyn Fn(&Press, &mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Primary,
    Secondary,
    Quiet,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Plain,
    /// A toggle that is on: accent.
    On,
    /// An open tab, tool or panel.
    Selected,
}

/// A button with words, an icon, or both. The name is what it does, also when only the icon
/// shows.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    name: SharedString,
    key: SharedString,
    label: Option<SharedString>,
    icon: Option<(Icon, f32)>,
    chevron: bool,
    tone: Tone,
    state: State,
    fills: bool,
    is_toggle: bool,
    disabled: Option<SharedString>,
    height: f32,
    padding: f32,
    size: Type,
    colour: Option<Rgba>,
    icon_colour: Option<Rgba>,
    round: bool,
    is_filled: bool,
    shows_key: bool,
    on_press: Option<OnPress>,
}

impl Button {
    fn new(id: impl Into<ElementId>, name: impl Into<SharedString>, tone: Tone) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            key: SharedString::default(),
            label: None,
            icon: None,
            chevron: false,
            tone,
            state: State::Plain,
            fills: true,
            is_toggle: false,
            disabled: None,
            height: theme::CONTROL,
            padding: 12.0,
            size: theme::BODY,
            colour: None,
            icon_colour: None,
            round: false,
            is_filled: false,
            shows_key: false,
            on_press: None,
        }
    }

    pub fn icon(id: impl Into<ElementId>, icon: Icon, name: impl Into<SharedString>) -> Self {
        let mut button = Self::new(id, name, Tone::Quiet);
        button.icon = Some((icon, 16.0));
        button
    }

    fn worded(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: Tone) -> Self {
        let label = label.into();
        let mut button = Self::new(id, label.clone(), tone);
        button.label = Some(label);
        button
    }

    pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::worded(id, label, Tone::Primary)
    }

    pub fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::worded(id, label, Tone::Secondary)
    }

    pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        let mut button = Self::worded(id, label, Tone::Quiet);
        button.padding = 8.0;
        button
    }

    pub fn named(mut self, name: impl Into<SharedString>) -> Self {
        self.name = name.into();
        self
    }

    pub fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.key = key.into();
        self
    }

    pub fn icon_size(mut self, size: f32) -> Self {
        self.icon = self.icon.map(|(icon, _)| (icon, size));
        self
    }

    pub fn with_icon(mut self, icon: Icon) -> Self {
        self.icon = Some((icon, 14.0));
        self
    }

    pub fn chevron(mut self) -> Self {
        self.chevron = true;
        self
    }

    /// A toggle of something that is on or off, shown in accent.
    pub fn on(mut self, on: bool) -> Self {
        self.is_toggle = true;
        self.state = if on { State::On } else { State::Plain };
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.is_toggle = true;
        self.state = if selected {
            State::Selected
        } else {
            State::Plain
        };
        self
    }

    /// Selection shows in the icon's colour alone.
    pub fn without_fill(mut self) -> Self {
        self.fills = false;
        self
    }

    /// The reason it can't be used, if it can't.
    pub fn disabled(mut self, reason: Option<impl Into<SharedString>>) -> Self {
        self.disabled = reason.map(Into::into);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self
    }

    pub fn size(mut self, size: Type) -> Self {
        self.size = size;
        self
    }

    pub fn colour(mut self, colour: Rgba) -> Self {
        self.colour = Some(colour);
        self
    }

    pub fn icon_colour(mut self, colour: Rgba) -> Self {
        self.icon_colour = Some(colour);
        self
    }

    pub fn round(mut self) -> Self {
        self.round = true;
        self
    }

    /// Writes the key beside the label.
    pub fn shows_key(mut self) -> Self {
        self.shows_key = true;
        self
    }

    /// Has its own ground also when nothing is on it.
    pub fn filled(mut self) -> Self {
        self.is_filled = true;
        self
    }

    pub fn on_press(mut self, press: impl Fn(&Press, &mut Window, &mut App) + 'static) -> Self {
        self.on_press = Some(Rc::new(press));
        self
    }

    fn ink(&self) -> Rgba {
        if self.disabled.is_some() {
            return theme::DISABLED;
        }
        match (self.tone, self.state) {
            (_, State::On) => theme::ACCENT,
            (_, State::Selected) => theme::TEXT,
            (Tone::Primary, _) => theme::ON_PRIMARY,
            (Tone::Quiet, _) if self.label.is_none() => self.colour.unwrap_or(theme::TEXT_2),
            _ => self.colour.unwrap_or(theme::TEXT),
        }
    }

    fn ground(&self) -> Rgba {
        match self.tone {
            Tone::Primary if self.disabled.is_none() => theme::TEXT,
            Tone::Primary | Tone::Secondary => theme::RAISED,
            _ if self.is_filled => theme::ACTIVE,
            _ if self.fills && self.state == State::Selected => theme::ACTIVE,
            _ => theme::CLEAR,
        }
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let ink = self.ink();
        let ground = self.ground();
        let is_square = self.label.is_none() && !self.chevron;
        let (hover, pressed) = match self.tone {
            Tone::Primary => (theme::PRIMARY_HOVER, theme::PRIMARY_PRESSED),
            _ if ground == theme::ACTIVE => (theme::ACTIVE, theme::ACTIVE),
            _ => (theme::HOVER, theme::ACTIVE),
        };
        let place = Rc::new(Cell::new(Bounds::default()));
        let placed = place.clone();
        let measure = canvas(move |bounds, _, _| placed.set(bounds), |_, _, _, _| ());
        let enabled = self.disabled.is_none();
        let weight = match self.tone {
            Tone::Quiet if self.colour.is_some() => theme::REGULAR,
            _ => theme::MEDIUM,
        };
        let press = self.on_press.filter(|_| enabled);
        let key = (self.shows_key && !self.key.is_empty())
            .then(|| words(self.key.clone(), theme::SMALL, theme::TEXT_3).pl(px(3.0)));
        let icon_ink = self.icon_colour.filter(|_| enabled).unwrap_or(ink);
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.name.clone())
            .when(!self.key.is_empty(), |it| {
                it.aria_keyshortcuts(self.key.clone())
            })
            .when_some(self.disabled.clone(), |it, reason| {
                it.aria_description(format!("Unavailable. {reason}"))
            })
            .when(self.is_toggle, |it| {
                it.aria_toggled(match self.state {
                    State::Plain => Toggled::False,
                    _ => Toggled::True,
                })
            })
            .tab_index(0)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .gap(px(4.0))
            .h(px(self.height))
            .when(is_square, |it| it.w(px(self.height)))
            .when(!is_square, |it| it.px(px(self.padding)))
            .map(|it| match self.round {
                true => it.rounded_full(),
                false => it.rounded(theme::RADIUS_CONTROL),
            })
            .bg(ground)
            .type_size(self.size)
            .font_weight(weight)
            .text_color(ink)
            .whitespace_nowrap()
            .cursor(match enabled {
                true => CursorStyle::PointingHand,
                false => CursorStyle::OperationNotAllowed,
            })
            .when(enabled, |it| {
                it.hover(|style| style.bg(hover))
                    .active(|style| style.bg(pressed))
            })
            .focus_visible(ring)
            .tooltip(Tip::view(self.name, self.key, self.disabled))
            .tooltip_show_delay(theme::TOOLTIP_AFTER)
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .when_some(press, |it, press| {
                it.on_click(move |_: &ClickEvent, window, cx| {
                    cx.stop_propagation();
                    let bounds = place.get();
                    press(&Press { bounds }, window, cx);
                })
            })
            .child(measure.absolute().inset_0())
            .children(self.icon.map(|(name, size)| icon(name, size, icon_ink)))
            .children(self.label)
            .children(key)
            .children(self.chevron.then(|| {
                icon(
                    Icon::ChevronDown,
                    13.0,
                    self.colour.unwrap_or(theme::TEXT_3),
                )
            }))
    }
}
