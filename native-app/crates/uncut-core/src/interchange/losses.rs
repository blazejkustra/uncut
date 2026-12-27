use indexmap::IndexSet;
use uncut_model::{Item, JsonField, Project, TimedModule};

use crate::plan::item_name;

/// Sentences for the user, each once.
pub(super) type Warnings = IndexSet<String>;

const CROSSFADE: &str = "transition.crossfade";

pub(super) fn warn_of_dissolve(name: &str, transition: &TimedModule, warnings: &mut Warnings) {
    if transition.module != CROSSFADE {
        warnings.insert(format!("{name}'s transition is written as a dissolve."));
    }
}

/// Adds what no file can carry of an item.
pub(super) fn warn_of_losses(project: &Project, item: &Item, warnings: &mut Warnings) {
    let name = item_name(project, item);
    let mut lost = |is_lost: bool, what: &str| {
        if is_lost {
            warnings.insert(format!("{name}{what}"));
        }
    };
    let effects = item.effects.iter().flatten();
    let has_transform = item.transform.as_ref().is_some_and(|transform| {
        let fields = transform.to_value();
        fields.as_object().is_some_and(|fields| !fields.is_empty())
    });
    lost(
        effects.clone().any(|effect| effect.bypass != Some(true)),
        "'s effects and colour are left out.",
    );
    lost(
        item.keys.iter().flatten().next().is_some(),
        "'s keyframes are left out.",
    );
    lost(has_transform, "'s position, size and opacity are left out.");
    lost(item.animation.is_some(), "'s animation is left out.");
    lost(
        item.loops == Some(true),
        " plays once: its loop is left out.",
    );
}
