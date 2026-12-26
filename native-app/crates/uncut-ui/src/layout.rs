//! Which panels are open and how large, for a window and a view. Changing view moves the same
//! panels to other sizes.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ViewKind {
    Chat,
    #[default]
    Edit,
    Timeline,
}

impl ViewKind {
    pub const ALL: [Self; 3] = [Self::Chat, Self::Edit, Self::Timeline];

    pub fn name(self) -> &'static str {
        match self {
            Self::Chat => "Chat",
            Self::Edit => "Edit",
            Self::Timeline => "Timeline",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Panel {
    Library,
    Inspector,
    Chat,
}

/// What a view remembers.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub library: bool,
    pub inspector: bool,
    pub chat: bool,
    pub timeline: bool,
    pub library_width: f32,
    pub inspector_width: f32,
    pub chat_width: f32,
    pub timeline_height: f32,
}

pub const TITLE_BAR: f32 = 44.0;
pub const STRIP: f32 = 56.0;
pub const EDIT_BAR: f32 = 40.0;
const LIBRARY: (f32, f32, f32) = (240.0, 296.0, 480.0);
const INSPECTOR: (f32, f32, f32) = (264.0, 296.0, 420.0);
const CHAT: (f32, f32, f32) = (320.0, 360.0, 560.0);
const CHAT_IN_CHAT: f32 = 440.0;
const TIMELINE: f32 = 308.0;
const TIMELINE_TALL: f32 = 544.0;
const TIMELINE_LEAST: f32 = 200.0;
/// The viewer is never narrower, and a third side panel needs a little more.
const VIEWER_LEAST: f32 = 400.0;
const VIEWER_BESIDE_THREE: f32 = 480.0;
const ONE_PANEL_UNDER: f32 = 1000.0;
const VIEWER_LEAST_HEIGHT: f32 = 204.0;

impl Shape {
    pub fn of(view: ViewKind) -> Self {
        Self {
            library: view != ViewKind::Chat,
            inspector: view == ViewKind::Timeline,
            chat: view != ViewKind::Timeline,
            timeline: true,
            library_width: LIBRARY.1,
            inspector_width: INSPECTOR.1,
            chat_width: match view {
                ViewKind::Chat => CHAT_IN_CHAT,
                _ => CHAT.1,
            },
            timeline_height: match view {
                ViewKind::Timeline => TIMELINE_TALL,
                _ => TIMELINE,
            },
        }
    }

    pub fn is_open(&self, panel: Panel) -> bool {
        match panel {
            Panel::Library => self.library,
            Panel::Inspector => self.inspector,
            Panel::Chat => self.chat,
        }
    }

    fn set_open(&mut self, panel: Panel, open: bool) {
        match panel {
            Panel::Library => self.library = open,
            Panel::Inspector => self.inspector = open,
            Panel::Chat => self.chat = open,
        }
    }

    /// What of it a window has room for.
    pub fn shown(&self, window: f32) -> Self {
        let mut shown = *self;
        if window < ONE_PANEL_UNDER {
            shown.keep_one();
        }
        shown
    }

    /// Opens or closes a panel and closes others that no longer have room beside it.
    pub fn toggle(&mut self, panel: Panel, window: f32) {
        *self = self.shown(window);
        self.set_open(panel, !self.is_open(panel));
        if self.is_open(panel) {
            self.make_room(panel, window);
        }
    }

    fn make_room(&mut self, keep: Panel, window: f32) {
        if window < ONE_PANEL_UNDER {
            for panel in [Panel::Library, Panel::Inspector, Panel::Chat] {
                self.set_open(panel, panel == keep);
            }
            return;
        }
        let all = self.library && self.inspector && self.chat;
        if all && self.viewer_width(window) < VIEWER_BESIDE_THREE {
            match keep {
                Panel::Library => self.inspector = false,
                _ => self.library = false,
            }
        }
    }

    fn viewer_width(&self, window: f32) -> f32 {
        let width = |open: bool, width: f32| if open { width } else { 0.0 };
        window
            - width(self.library, self.library_width)
            - width(self.inspector, self.inspector_width)
            - width(self.chat, self.chat_width)
    }

    pub fn resize(&mut self, divider: Divider, size: f32) {
        let clamp = |limits: (f32, f32, f32)| size.clamp(limits.0, limits.2);
        match divider {
            Divider::Library => self.library_width = clamp(LIBRARY),
            Divider::Inspector => self.inspector_width = clamp(INSPECTOR),
            Divider::Chat => self.chat_width = clamp(CHAT),
            Divider::Timeline => self.timeline_height = size.max(TIMELINE_LEAST),
        }
    }

    /// The same with every size inside its limits.
    pub fn sound(mut self) -> Self {
        self.resize(Divider::Library, self.library_width);
        self.resize(Divider::Inspector, self.inspector_width);
        self.resize(Divider::Chat, self.chat_width);
        self.resize(Divider::Timeline, self.timeline_height);
        self
    }

    pub fn reset(&mut self, divider: Divider, view: ViewKind) {
        let fresh = Self::of(view);
        match divider {
            Divider::Library => self.library_width = fresh.library_width,
            Divider::Inspector => self.inspector_width = fresh.inspector_width,
            Divider::Chat => self.chat_width = fresh.chat_width,
            Divider::Timeline => self.timeline_height = fresh.timeline_height,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Divider {
    Library,
    Inspector,
    Chat,
    Timeline,
}

/// The sizes to draw. A closed panel is 0 wide.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrangement {
    pub library: f32,
    pub inspector: f32,
    pub chat: f32,
    pub timeline: f32,
    /// The library lies over the viewer.
    pub drawer: bool,
    /// The chat reaches down to the window's edge and the timeline is a strip beside it.
    pub is_chat: bool,
    pub transport: f32,
    /// The window is too low for the usual lanes.
    pub is_low: bool,
}

impl Arrangement {
    pub fn new(window: (f32, f32), view: ViewKind, shape: &Shape) -> Self {
        let (width, height) = window;
        let mut open = shape.shown(width);
        if width < ONE_PANEL_UNDER {
            open.chat_width = CHAT.0;
        }
        let drawer = open.library && (ONE_PANEL_UNDER..1200.0).contains(&width);
        let is_chat = view == ViewKind::Chat;
        let size = |open: bool, size: f32| if open { size } else { 0.0 };
        let library = size(open.library, open.library_width);
        let mut inspector = size(open.inspector, open.inspector_width);
        let mut chat = size(open.chat, open.chat_width);
        let beside = if drawer { 0.0 } else { library };
        let mut missing = VIEWER_LEAST - (width - beside - inspector - chat);
        for (panel, least) in [(&mut chat, CHAT.0), (&mut inspector, INSPECTOR.0)] {
            let given = missing.min(*panel - least).max(0.0);
            *panel -= given;
            missing -= given;
        }
        let tallest = (height - TITLE_BAR - VIEWER_LEAST_HEIGHT).max(TIMELINE_LEAST);
        Self {
            library,
            inspector,
            chat,
            timeline: match (shape.timeline, is_chat) {
                (false, _) => 0.0,
                (true, true) => STRIP,
                (true, false) => shape.timeline_height.min(tallest),
            },
            drawer,
            is_chat,
            transport: if height < 720.0 { 36.0 } else { 44.0 },
            is_low: height < 720.0,
        }
    }

    /// Part of the way from one arrangement to another.
    pub fn between(from: &Self, to: &Self, part: f32) -> Self {
        let mix = |from: f32, to: f32| (from + (to - from) * part).round();
        Self {
            library: mix(from.library, to.library),
            inspector: mix(from.inspector, to.inspector),
            chat: mix(from.chat, to.chat),
            timeline: mix(from.timeline, to.timeline),
            ..*to
        }
    }
}

impl Shape {
    /// The chat matters most in its view, the library elsewhere.
    fn keep_one(&mut self) {
        let panels = [Panel::Chat, Panel::Inspector, Panel::Library];
        let kept = panels.into_iter().find(|panel| self.is_open(*panel));
        for panel in panels {
            self.set_open(panel, Some(panel) == kept);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arranged(width: f32, height: f32, view: ViewKind) -> Arrangement {
        Arrangement::new((width, height), view, &Shape::of(view))
    }

    #[test]
    fn the_sizes_of_the_design_at_its_window() {
        let edit = arranged(1440.0, 900.0, ViewKind::Edit);
        assert_eq!(
            (edit.library, edit.inspector, edit.chat),
            (296.0, 0.0, 360.0)
        );
        assert_eq!((edit.timeline, edit.transport), (308.0, 44.0));
        let timeline = arranged(1440.0, 900.0, ViewKind::Timeline);
        assert_eq!((timeline.library, timeline.inspector), (296.0, 296.0));
        assert_eq!((timeline.chat, timeline.timeline), (0.0, 544.0));
        let chat = arranged(1440.0, 900.0, ViewKind::Chat);
        assert_eq!((chat.library, chat.chat, chat.timeline), (0.0, 440.0, 56.0));
        assert!(chat.is_chat);
    }

    #[test]
    fn a_panel_that_would_crowd_the_viewer_closes_another() {
        let mut shape = Shape::of(ViewKind::Edit);
        shape.toggle(Panel::Inspector, 1400.0);
        assert!(shape.inspector && shape.chat && !shape.library);
        shape.toggle(Panel::Library, 1400.0);
        assert!(shape.library && !shape.inspector);
        let mut wide = Shape::of(ViewKind::Edit);
        wide.toggle(Panel::Inspector, 1720.0);
        assert!(wide.library && wide.inspector && wide.chat);
    }

    #[test]
    fn small_windows_keep_a_usable_viewer() {
        for width in [960.0, 999.0, 1000.0, 1100.0, 1199.0, 1200.0, 1440.0, 1720.0] {
            for view in ViewKind::ALL {
                let it = arranged(width, 600.0, view);
                let library = if it.drawer { 0.0 } else { it.library };
                let viewer = width - library - it.inspector - it.chat;
                assert!(viewer >= VIEWER_LEAST, "{width} {view:?} {viewer}");
                assert!(600.0 - TITLE_BAR - it.timeline >= VIEWER_LEAST_HEIGHT);
            }
        }
    }

    #[test]
    fn a_middling_window_makes_the_library_a_drawer() {
        assert!(arranged(1100.0, 800.0, ViewKind::Edit).drawer);
        assert!(!arranged(1200.0, 800.0, ViewKind::Edit).drawer);
        let small = arranged(980.0, 800.0, ViewKind::Edit);
        assert_eq!((small.library, small.chat), (0.0, 320.0));
    }

    #[test]
    fn a_panel_a_small_window_hides_opens_with_one_press() {
        let mut shape = Shape::of(ViewKind::Edit);
        assert!(!shape.shown(960.0).library && shape.shown(960.0).chat);
        shape.toggle(Panel::Library, 960.0);
        assert!(shape.library && !shape.chat);
        shape.toggle(Panel::Library, 960.0);
        assert!(!shape.library && !shape.chat);
    }

    #[test]
    fn dividers_have_limits_and_go_back() {
        let mut shape = Shape::of(ViewKind::Edit);
        shape.resize(Divider::Library, 900.0);
        shape.resize(Divider::Timeline, 10.0);
        assert_eq!((shape.library_width, shape.timeline_height), (480.0, 200.0));
        shape.reset(Divider::Library, ViewKind::Edit);
        assert_eq!(shape.library_width, 296.0);
    }

    #[test]
    fn a_view_change_ends_exactly_at_the_new_sizes() {
        let from = arranged(1440.0, 900.0, ViewKind::Edit);
        let to = arranged(1440.0, 900.0, ViewKind::Timeline);
        assert_eq!(Arrangement::between(&from, &to, 1.0), to);
        assert_eq!(Arrangement::between(&from, &to, 0.0).timeline, 308.0);
    }
}
