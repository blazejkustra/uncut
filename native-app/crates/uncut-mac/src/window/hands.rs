//! AppKit events sent to one of our own windows. The user's pointer and keyboard are never touched.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType, NSWindow};
use objc2_core_graphics::{CGEvent, CGEventFlags, CGScrollEventUnit};
use objc2_foundation::{NSPoint, NSRange, NSString};

use super::GpuiView;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Move,
    Down,
    Drag,
    Up,
    RightDown,
    RightUp,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hands {
    pub command: bool,
    pub shift: bool,
    pub option: bool,
    pub control: bool,
}

impl Hands {
    fn flags(self) -> NSEventModifierFlags {
        let mut flags = NSEventModifierFlags::empty();
        flags.set(NSEventModifierFlags::Command, self.command);
        flags.set(NSEventModifierFlags::Shift, self.shift);
        flags.set(NSEventModifierFlags::Option, self.option);
        flags.set(NSEventModifierFlags::Control, self.control);
        flags
    }

    fn event_flags(self) -> CGEventFlags {
        let mut flags = CGEventFlags::empty();
        flags.set(CGEventFlags::MaskCommand, self.command);
        flags.set(CGEventFlags::MaskShift, self.shift);
        flags.set(CGEventFlags::MaskAlternate, self.option);
        flags.set(CGEventFlags::MaskControl, self.control);
        flags
    }

    /// `x` and `y` in window points, y down.
    pub fn mouse(self, view: &GpuiView, kind: MouseKind, x: f64, y: f64, clicks: isize) {
        let Some(window) = view.0.window() else {
            return;
        };
        let Some(event) = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            event_type(kind),
            flipped(view, x, y),
            self.flags(),
            0.0,
            window.windowNumber(),
            None,
            0,
            clicks,
            1.0,
        ) else {
            return;
        };
        if kind == MouseKind::Move {
            // SAFETY: `mouseMoved:` takes an event. A window that isn't key drops this one kind.
            let _: () = unsafe { msg_send![&*view.0, mouseMoved: &*event] };
        } else {
            window.sendEvent(&event);
        }
    }

    pub fn scroll(self, view: &GpuiView, x: f64, y: f64, across: i32, down: i32) {
        let Some(window) = view.0.window() else {
            return;
        };
        let Some(event) =
            CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, down, across, 0)
        else {
            return;
        };
        CGEvent::set_location(
            Some(&event),
            windowless_location(&window, flipped(view, x, y)),
        );
        CGEvent::set_flags(Some(&event), self.event_flags());
        if let Some(event) = NSEvent::eventWithCGEvent(&event) {
            window.sendEvent(&event);
        }
    }

    /// Presses and releases a physical key. The current layout works out the characters.
    pub fn key(self, view: &GpuiView, code: u16) {
        let Some(window) = view.0.window() else {
            return;
        };
        for down in [true, false] {
            let Some(event) = CGEvent::new_keyboard_event(None, code, down) else {
                return;
            };
            CGEvent::set_flags(Some(&event), self.event_flags());
            if let Some(event) = NSEvent::eventWithCGEvent(&event) {
                self.send_key(&window, &event);
            }
        }
    }

    /// Menu shortcuts reach a window through `performKeyEquivalent:` first, as from the keyboard.
    fn send_key(self, window: &NSWindow, event: &Retained<NSEvent>) {
        let is_down = event.r#type() == NSEventType::KeyDown;
        let taken = is_down && self.command && window.performKeyEquivalent(event);
        if !taken {
            window.sendEvent(event);
        }
    }

    /// Text as an input method commits it.
    pub fn text(view: &GpuiView, text: &str) {
        let text = NSString::from_str(text);
        let nowhere = NSRange::new(isize::MAX as usize, 0);
        // SAFETY: GPUI's view implements NSTextInputClient, and a range at NSNotFound means the
        // current selection.
        let _: () = unsafe { msg_send![&*view.0, insertText: &*text, replacementRange: nowhere] };
    }
}

fn event_type(kind: MouseKind) -> NSEventType {
    match kind {
        MouseKind::Move => NSEventType::MouseMoved,
        MouseKind::Down => NSEventType::LeftMouseDown,
        MouseKind::Drag => NSEventType::LeftMouseDragged,
        MouseKind::Up => NSEventType::LeftMouseUp,
        MouseKind::RightDown => NSEventType::RightMouseDown,
        MouseKind::RightUp => NSEventType::RightMouseUp,
    }
}

fn flipped(view: &GpuiView, x: f64, y: f64) -> NSPoint {
    NSPoint::new(x, view.0.frame().size.height - y)
}

/// An event without a window reports its place on the screen as its place in the window.
fn windowless_location(window: &NSWindow, mut at: NSPoint) -> NSPoint {
    let height = window
        .screen()
        .map_or(0.0, |screen| screen.frame().size.height);
    at.y = height - at.y;
    at
}
