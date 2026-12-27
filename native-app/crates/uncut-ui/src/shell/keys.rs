//! The keys of a window with an open project.

use gpui::{App, Context, KeyDownEvent, KeyUpEvent, Keystroke, Window};

use super::{Shell, rail, window_tabs};
use crate::commands::run;
use crate::desk::Section;
use crate::keymap::{Command, command_of, key_of};
use crate::tool_keys::tool_of;

impl Shell {
    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stroke = &event.keystroke;
        let is_covered = self.models.popups.read(cx).is_open();
        let wants_tab = stroke.key == "tab" && stroke.modifiers.control && !is_covered;
        if wants_tab && window_tabs::show_next(stroke.modifiers.shift, window, cx) {
            cx.stop_propagation();
            return;
        }
        if !self.is_open(cx) || is_covered || is_typing(window) {
            self.keep_from_menu_bar(stroke, window, cx);
            return;
        }
        if stroke.key == "tab" && stroke.modifiers.control {
            cx.stop_propagation();
            self.next_region(stroke.modifiers.shift, window, cx);
            return;
        }
        if stroke.key == "menu" || (stroke.key == "f10" && stroke.modifiers.shift) {
            cx.stop_propagation();
            let lanes = self.timeline.read(cx).lanes.clone();
            lanes.update(cx, |lanes, cx| lanes.open_selection_menu(window, cx));
            return;
        }
        if self.answers_agent(stroke, cx) || rail::key(stroke, &self.models, window, cx) {
            cx.stop_propagation();
            return;
        }
        let presses_control = matches!(stroke.key.as_str(), "space" | "enter");
        if presses_control && !self.is_between_controls(window, cx) {
            return;
        }
        if self.models.slip.read(cx).is_open() {
            cx.stop_propagation();
            let slip = self.models.slip.clone();
            slip.update(cx, |slip, cx| slip.key(stroke, event.is_held, window, cx));
            return;
        }
        let key = key_of(stroke, self.models.host.key_code(), window);
        let Some(command) = command_of(&key, cx) else {
            return;
        };
        cx.stop_propagation();
        if event.is_held && !repeats(command) {
            return;
        }
        if self.is_in_library(window, cx) && self.is_kept_from_timeline(command, cx) {
            return;
        }
        if command == Command::Deselect && self.leave(window, cx) {
            return;
        }
        match tool_of(command) {
            Some(tool) => self
                .models
                .stage
                .update(cx, |stage, cx| stage.press_tool_key(tool, &stroke.key, cx)),
            None => run(command, &self.models, window, cx),
        }
    }

    pub(super) fn is_in_library(&self, window: &Window, cx: &App) -> bool {
        self.regions.library.contains_focused(window, cx)
    }

    /// What a key pressed in the library can't do to the clips selected on the timeline. The
    /// transcript is the timeline in words, so there the picked words go and the playhead splits.
    fn is_kept_from_timeline(&self, command: Command, cx: &App) -> bool {
        let is_transcript = self.models.desk.read(cx).section == Section::Transcript;
        match command {
            Command::Delete | Command::RippleDelete => {
                !(is_transcript && self.models.words.read(cx).has_picked())
            }
            Command::Duplicate | Command::Split | Command::SplitAll => !is_transcript,
            _ => false,
        }
    }

    /// macOS gives a key that nobody takes to the menu bar. The commands wait until the typing is
    /// over.
    fn keep_from_menu_bar(&self, stroke: &Keystroke, window: &Window, cx: &mut Context<Self>) {
        let key = key_of(stroke, self.models.host.key_code(), window);
        if stroke.modifiers.platform && command_of(&key, cx).is_some() {
            cx.stop_propagation();
        }
    }

    pub(super) fn key_up(&mut self, event: &KeyUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke.key;
        self.models
            .stage
            .update(cx, |stage, cx| stage.release_key(key, cx));
        if matches!(key.as_str(), "left" | "right") {
            self.models.slip.update(cx, |slip, _| slip.end());
        }
    }

    /// The keys of a request that waits in the chat.
    fn answers_agent(&self, stroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let held = &stroke.modifiers;
        let chat = self.chat.clone();
        match stroke.key.as_str() {
            "enter" if held.platform => chat.update(cx, |chat, cx| chat.reply(true, cx)),
            "backspace" if held.platform => chat.update(cx, |chat, cx| chat.reply(false, cx)),
            key if !held.modified() => match key.parse::<usize>() {
                Ok(number @ 1..=9) => chat.update(cx, |chat, cx| chat.choose(number - 1, cx)),
                _ => false,
            },
            _ => false,
        }
    }
}

/// These go on while their key is held.
fn repeats(command: Command) -> bool {
    use Command::{
        FrameBack, FrameForward, NextEdit, PreviousEdit, SecondBack, SecondForward, ZoomIn, ZoomOut,
    };
    matches!(
        command,
        FrameBack
            | FrameForward
            | SecondBack
            | SecondForward
            | PreviousEdit
            | NextEdit
            | ZoomIn
            | ZoomOut
    )
}

pub fn is_typing(window: &Window) -> bool {
    let contexts = window.context_stack();
    contexts.iter().any(|context| context.contains("Input"))
}
