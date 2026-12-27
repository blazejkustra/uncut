//! The test driver's input and what VoiceOver sees, through macOS.

use std::time::Duration;

use serde_json::{Value, json};
use uncut_mac::window::{AccessNode, GpuiView, MouseKind, processor_time, screen_is_on};
use uncut_ui::driver::{Hands, Held, Pointer};

pub struct MacHands(pub GpuiView);

fn keys(held: Held) -> uncut_mac::window::Hands {
    uncut_mac::window::Hands {
        command: held.command,
        shift: held.shift,
        option: held.option,
        control: held.control,
    }
}

fn node(node: AccessNode) -> Value {
    json!({
        "depth": node.depth, "role": node.role, "name": node.name, "value": node.value,
        "help": node.help, "enabled": node.enabled, "focused": node.focused,
        "x": node.x, "y": node.y, "width": node.width, "height": node.height,
    })
}

impl Hands for MacHands {
    fn pointer(&self, kind: Pointer, at: (f64, f64), clicks: isize, held: Held) {
        let kind = match kind {
            Pointer::Move => MouseKind::Move,
            Pointer::Down => MouseKind::Down,
            Pointer::Drag => MouseKind::Drag,
            Pointer::Up => MouseKind::Up,
            Pointer::RightDown => MouseKind::RightDown,
            Pointer::RightUp => MouseKind::RightUp,
            Pointer::MiddleDown => MouseKind::MiddleDown,
            Pointer::MiddleDrag => MouseKind::MiddleDrag,
            Pointer::MiddleUp => MouseKind::MiddleUp,
        };
        keys(held).mouse(&self.0, kind, at.0, at.1, clicks);
    }

    fn scroll(&self, at: (f64, f64), by: (i32, i32), held: Held) {
        keys(held).scroll(&self.0, at.0, at.1, by.0, by.1);
    }

    fn key(&self, code: u16, held: Held) {
        keys(held).key(&self.0, code);
    }

    fn text(&self, text: &str) {
        uncut_mac::window::Hands::text(&self.0, text);
    }

    fn resize(&self, width: f64, height: f64) {
        self.0.resize(width, height);
    }

    fn window_menu(&self) -> Vec<String> {
        uncut_mac::window::Hands::window_menu()
    }

    fn is_covered(&self) -> bool {
        uncut_mac::window::Hands::is_covered(&self.0)
    }

    fn perform(&self, action: &str) -> bool {
        uncut_mac::window::Hands::perform(&self.0, action)
    }

    fn tree(&self) -> Vec<Value> {
        self.0.access_tree().into_iter().map(node).collect()
    }

    fn screen_is_on(&self) -> bool {
        screen_is_on()
    }

    fn processor_time(&self) -> Duration {
        processor_time()
    }
}
