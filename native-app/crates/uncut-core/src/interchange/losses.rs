use indexmap::{IndexMap, IndexSet};
use uncut_model::{Item, JsonField, Project, TimedModule, Track};

use crate::plan::item_name;

/// Sentences for the user, each once.
pub(super) type Warnings = IndexSet<String>;

const CROSSFADE: &str = "transition.crossfade";

/// What a file for another editor lacks. The two sentences are about one item and about several,
/// and `{}` stands for the name of the one or for how many there are.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Kind(&'static str, &'static str);

pub(super) const FORWARDS: Kind = Kind(
    "{} plays forwards: the length of its file isn't known.",
    "{} clips play forwards: the lengths of their files aren't known.",
);
pub(super) const ENDS_EARLY: Kind = Kind(
    "{} ends with its file.",
    "{} clips end with their files, before their time is over.",
);
pub(super) const LOOP: Kind = Kind(
    "{} plays once: its loop is left out.",
    "{} clips play once: their loops are left out.",
);
pub(super) const ONE_SPEED: Kind = Kind(
    "{}'s speed changes are written as one even speed.",
    "The speed changes of {} clips are written as one even speed each.",
);
pub(super) const HELD_FRAME: Kind = Kind(
    "{}'s held last frame is left out.",
    "The held last frames of {} clips are left out.",
);
pub(super) const NO_FILE: Kind = Kind(
    "{} isn't in the EDL: it has no source file.",
    "{} items aren't in the EDL: they have no source file.",
);
pub(super) const PICTURE_TRACK: Kind = Kind(
    "Track {} isn't in the EDL: an EDL has one picture track.",
    "{} tracks aren't in the EDL: an EDL has one picture track.",
);
pub(super) const LONE_SOUND: Kind = Kind(
    "{} isn't in the EDL: only sound that is cut with the main track is.",
    "{} sounds aren't in the EDL: only sound that is cut with the main track is.",
);
pub(super) const HIDDEN_TRACK: Kind = Kind(
    "Hidden track {} is left out.",
    "{} hidden tracks are left out.",
);
pub(super) const NOT_CARRIED: Kind = Kind(
    "{} is left out: only clips, sounds and plain text carry over.",
    "{} items are left out: only clips, sounds and plain text carry over.",
);
pub(super) const GAP: Kind = Kind(
    "{} is a gap in the file: only clips carry over.",
    "{} items are gaps in the file: only clips carry over.",
);
const DISSOLVE: Kind = Kind(
    "{}'s transition is written as a dissolve.",
    "{} transitions are written as dissolves.",
);
const EFFECTS: Kind = Kind(
    "{}'s effects and colour are left out.",
    "The effects and colour of {} items are left out.",
);
const KEYFRAMES: Kind = Kind(
    "{}'s keyframes are left out.",
    "The keyframes of {} items are left out.",
);
const PLACE: Kind = Kind(
    "{}'s position, size and opacity are left out.",
    "The position, size and opacity of {} items are left out.",
);
const ANIMATION: Kind = Kind(
    "{}'s animation is left out.",
    "The animations of {} items are left out.",
);

/// The names of what each kind is about, by their ids.
#[derive(Default)]
pub(super) struct Losses(IndexMap<Kind, IndexMap<String, String>>);

impl Losses {
    pub fn of_item(&mut self, kind: Kind, project: &Project, item: &Item) {
        self.add(kind, &item.id, item_name(project, item));
    }

    pub fn of_track(&mut self, kind: Kind, track: &Track) {
        self.add(kind, &track.id, track.name.clone());
    }

    fn add(&mut self, kind: Kind, id: &str, name: String) {
        self.0.entry(kind).or_default().insert(id.to_owned(), name);
    }

    pub fn of_transition(&mut self, project: &Project, item: &Item, transition: &TimedModule) {
        if transition.module != CROSSFADE {
            self.of_item(DISSOLVE, project, item);
        }
    }

    /// Adds what no file can carry of an item.
    pub fn of_any_file(&mut self, project: &Project, item: &Item) {
        let mut effects = item.effects.iter().flatten();
        let has_transform = item.transform.as_ref().is_some_and(|transform| {
            let fields = transform.to_value();
            fields.as_object().is_some_and(|fields| !fields.is_empty())
        });
        let kinds = [
            (effects.any(|effect| effect.bypass != Some(true)), EFFECTS),
            (item.keys.iter().flatten().next().is_some(), KEYFRAMES),
            (has_transform, PLACE),
            (item.animation.is_some(), ANIMATION),
            (item.loops == Some(true), LOOP),
        ];
        for (is_lost, kind) in kinds {
            if is_lost {
                self.of_item(kind, project, item);
            }
        }
    }

    /// One for each kind.
    pub fn sentences(&self) -> Vec<String> {
        let sentence = |(Kind(one, several), names): (&Kind, &IndexMap<String, String>)| match names
            .values()
            .next()
        {
            Some(name) if names.len() == 1 => one.replacen("{}", name, 1),
            _ => several.replacen("{}", &names.len().to_string(), 1),
        };
        self.0.iter().map(sentence).collect()
    }
}
