//! A tool's key: a tap picks the tool, and a key that is held lends it until it is let go.

use std::time::{Duration, Instant};

use gpui::Context;

use crate::keymap::Command;
use crate::stage::{Stage, Tool};

const TAP: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq)]
struct Held {
    key: String,
    /// The tool to go back to.
    from: Tool,
    since: Instant,
    was_used: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolKeys {
    held: Option<Held>,
}

impl ToolKeys {
    /// With another tool's key still down, the tool from before that one comes back.
    fn down(&mut self, key: &str, tool: Tool, now: Instant) {
        let before = self.held.take();
        self.held = Some(Held {
            key: key.to_string(),
            from: before.as_ref().map_or(tool, |held| held.from),
            since: now,
            was_used: before.is_some(),
        });
    }

    fn used(&mut self) {
        if let Some(held) = &mut self.held {
            held.was_used = true;
        }
    }

    /// The tool to go back to, if the key was held.
    fn up(&mut self, key: &str, now: Instant) -> Option<Tool> {
        let held = self.held.take_if(|held| held.key == key)?;
        (held.was_used || now - held.since >= TAP).then_some(held.from)
    }

    fn blur(&mut self) -> Option<Tool> {
        self.held.take().map(|held| held.from)
    }
}

pub fn tool_of(command: Command) -> Option<Tool> {
    match command {
        Command::ToolSelect => Some(Tool::Select),
        Command::ToolBlade => Some(Tool::Blade),
        Command::ToolHand => Some(Tool::Hand),
        Command::ToolSlip => Some(Tool::Slip),
        Command::ToolRoll => Some(Tool::Roll),
        _ => None,
    }
}

impl Stage {
    pub fn press_tool_key(&mut self, tool: Tool, key: &str, cx: &mut Context<Self>) {
        self.keys.down(key, self.tool, Instant::now());
        self.pick_tool(tool, cx);
    }

    pub fn release_key(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(tool) = self.keys.up(key, Instant::now()) {
            self.pick_tool(tool, cx);
        }
    }

    /// The pointer did something with the tool.
    pub fn use_tool(&mut self) {
        self.keys.used();
    }

    /// The window can't hear the key any more.
    pub fn forget_keys(&mut self, cx: &mut Context<Self>) {
        if let Some(tool) = self.keys.blur() {
            self.pick_tool(tool, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_millis(300);

    #[test]
    fn a_tap_picks_and_a_hold_lends() {
        let (mut keys, start) = (ToolKeys::default(), Instant::now());
        keys.down("y", Tool::Select, start);
        assert_eq!(keys.up("y", start + TAP / 2), None);
        keys.down("n", Tool::Slip, start);
        assert_eq!(keys.up("x", start + LONG), None);
        assert_eq!(keys.up("n", start + LONG), Some(Tool::Slip));
        assert_eq!(keys.up("n", start + LONG), None);
    }

    #[test]
    fn a_tool_that_was_used_goes_back_at_once() {
        let (mut keys, start) = (ToolKeys::default(), Instant::now());
        keys.down("y", Tool::Hand, start);
        keys.used();
        assert_eq!(keys.up("y", start), Some(Tool::Hand));
    }

    #[test]
    fn two_held_keys_go_back_to_the_first_tool() {
        let (mut keys, start) = (ToolKeys::default(), Instant::now());
        keys.down("y", Tool::Select, start);
        keys.down("n", Tool::Slip, start);
        assert_eq!(keys.up("y", start), None);
        assert_eq!(keys.up("n", start), Some(Tool::Select));
    }

    #[test]
    fn a_window_that_lost_the_keyboard_gives_the_tool_back() {
        let mut keys = ToolKeys::default();
        keys.down("y", Tool::Blade, Instant::now());
        assert_eq!(keys.blur(), Some(Tool::Blade));
        assert_eq!(keys.blur(), None);
    }
}
