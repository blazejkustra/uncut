//! A preset with the user's changes on top, and what a new key runs into.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

use super::{Command, Preset, reserved};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Choice {
    pub preset: Preset,
    /// All keys of a command whose keys were changed.
    pub changes: BTreeMap<Command, Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Free,
    /// The command has it already.
    Same,
    Taken(Command),
    Reserved(&'static str),
}

/// What becomes of the command that had a key before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settle {
    /// It gets the key that was replaced.
    Swap,
    Replace,
}

impl Choice {
    pub fn of(preset: Preset) -> Self {
        Self {
            preset,
            changes: BTreeMap::new(),
        }
    }

    pub fn keys(&self, command: Command) -> Vec<String> {
        match self.changes.get(&command) {
            Some(keys) => keys.clone(),
            None => self.preset.keys(command),
        }
    }

    pub fn command(&self, key: &str) -> Option<Command> {
        let mut commands = Command::ALL.iter().copied();
        commands.find(|command| self.keys(*command).iter().any(|it| it == key))
    }

    pub fn is_changed(&self, command: Command) -> bool {
        self.changes.contains_key(&command)
    }

    pub fn check(&self, command: Command, key: &str) -> Check {
        if let Some(by) = reserved(key) {
            return Check::Reserved(by);
        }
        match self.command(key) {
            Some(by) if by == command => Check::Same,
            Some(by) => Check::Taken(by),
            None => Check::Free,
        }
    }

    /// Changes that are the same as the preset are none.
    fn set(&mut self, command: Command, keys: Vec<String>) {
        if keys == self.preset.keys(command) {
            self.changes.remove(&command);
        } else {
            self.changes.insert(command, keys);
        }
    }

    /// Gives a key to a command, in the place of its key at `slot` or as one more. Reserved keys
    /// change nothing.
    pub fn assign(&mut self, command: Command, key: &str, slot: Option<usize>, settle: Settle) {
        let check = self.check(command, key);
        if matches!(check, Check::Reserved(_)) {
            return;
        }
        let mut keys = self.keys(command);
        let old = slot.and_then(|slot| keys.get(slot).cloned());
        match (slot, &old) {
            (Some(slot), Some(_)) => {
                keys[slot] = key.to_string();
                let mut index = 0;
                keys.retain(|it| {
                    index += 1;
                    it != key || index == slot + 1
                });
            }
            _ => {
                keys.retain(|it| it != key);
                keys.push(key.to_string());
            }
        }
        self.set(command, keys);
        if let Check::Taken(by) = check {
            self.take(by, key, old.filter(|_| settle == Settle::Swap));
        }
    }

    fn take(&mut self, from: Command, key: &str, instead: Option<String>) {
        let mut keys = self.keys(from);
        let instead = instead.filter(|instead| !keys.contains(instead));
        match (keys.iter().position(|it| it == key), instead) {
            (Some(at), Some(instead)) => keys[at] = instead,
            (Some(at), None) => drop(keys.remove(at)),
            (None, _) => {}
        }
        self.set(from, keys);
    }

    pub fn remove(&mut self, command: Command, slot: usize) {
        let mut keys = self.keys(command);
        if slot < keys.len() {
            keys.remove(slot);
            self.set(command, keys);
        }
    }

    /// Without keys that became the menu's since they were chosen. A command that loses all of
    /// them has the preset's again.
    pub fn cleaned(mut self) -> Self {
        self.changes.retain(|_, keys| {
            let had_none = keys.is_empty();
            let mut kept = HashSet::new();
            keys.retain(|key| {
                !key.is_empty() && reserved(key).is_none() && kept.insert(key.clone())
            });
            had_none || !keys.is_empty()
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_of_every_preset_runs_one_command_and_none_of_the_menus() {
        for preset in Preset::ALL {
            let choice = Choice::of(preset);
            let keys = Command::ALL
                .iter()
                .flat_map(|command| choice.keys(*command));
            let mut keys: Vec<String> = keys.collect();
            let count = keys.len();
            keys.sort();
            keys.dedup();
            assert_eq!(keys.len(), count, "{preset:?}");
            assert!(keys.iter().all(|key| reserved(key).is_none()), "{preset:?}");
        }
    }

    #[test]
    fn a_preset_keeps_uncuts_keys_except_those_it_gives_away() {
        let resolve = Choice::of(Preset::Resolve);
        assert_eq!(resolve.keys(Command::ToolBlade), ["B"]);
        assert_eq!(resolve.keys(Command::ToolHand), ["H"]);
        assert_eq!(resolve.keys(Command::MarkIn), ["I"]);
        let final_cut = Choice::of(Preset::FinalCut);
        assert_eq!(final_cut.command("⌫"), Some(Command::RippleDelete));
        assert_eq!(final_cut.keys(Command::NextEdit), ["↓", "'"]);
        assert_eq!(final_cut.command("]"), None);
        assert_eq!(
            Choice::of(Preset::Premiere).command("⌘K"),
            Some(Command::Split)
        );
    }

    #[test]
    fn a_free_key_is_one_more_or_takes_a_place() {
        let mut choice = Choice::default();
        assert_eq!(choice.check(Command::Split, "X"), Check::Free);
        choice.assign(Command::Split, "X", None, Settle::Replace);
        assert_eq!(choice.keys(Command::Split), ["S", "⌘B", "X"]);
        choice.assign(Command::Split, "W", Some(0), Settle::Replace);
        assert_eq!(choice.keys(Command::Split), ["W", "⌘B", "X"]);
        choice.assign(Command::Split, "X", Some(0), Settle::Replace);
        assert_eq!(choice.keys(Command::Split), ["X", "⌘B"]);
        choice.assign(Command::Split, "S", Some(0), Settle::Replace);
        assert!(!choice.is_changed(Command::Split));
    }

    #[test]
    fn a_taken_key_is_swapped_or_replaced() {
        let taken = Check::Taken(Command::ToolBlade);
        assert_eq!(Choice::default().check(Command::Split, "C"), taken);
        let mut swapped = Choice::default();
        swapped.assign(Command::Split, "C", Some(0), Settle::Swap);
        assert_eq!(swapped.keys(Command::Split), ["C", "⌘B"]);
        assert_eq!(swapped.keys(Command::ToolBlade), ["S"]);
        let mut replaced = Choice::default();
        replaced.assign(Command::Split, "C", Some(0), Settle::Replace);
        assert!(replaced.keys(Command::ToolBlade).is_empty());
        replaced.changes.remove(&Command::ToolBlade);
        assert_eq!(replaced.keys(Command::ToolBlade), ["C"]);
    }

    #[test]
    fn the_menus_keys_are_refused_also_when_they_come_from_a_file() {
        let mut choice = Choice::default();
        let check = choice.check(Command::Split, "⌘Z");
        assert_eq!(check, Check::Reserved("Undo"));
        choice.assign(Command::Split, "⌘Z", None, Settle::Replace);
        assert_eq!(choice, Choice::default());
        let told = r#"{"preset":"resolve","changes":{"split":["⌘Z"],"play":["P","⌘E"],"fit":[]}}"#;
        let read: Choice = serde_json::from_str(told).unwrap();
        let read = read.cleaned();
        assert_eq!(read.keys(Command::Split), ["⌘B", "⌘\\"]);
        assert_eq!(read.keys(Command::Play), ["P"]);
        assert!(read.keys(Command::Fit).is_empty());
    }

    #[test]
    fn a_key_can_be_removed() {
        let mut choice = Choice::default();
        choice.remove(Command::Split, 0);
        assert_eq!(choice.keys(Command::Split), ["⌘B"]);
        choice.remove(Command::Split, 0);
        choice.remove(Command::Split, 0);
        assert!(choice.keys(Command::Split).is_empty());
        assert_eq!(choice.command("S"), None);
    }
}
