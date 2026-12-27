//! What this Mac remembers about how Uncut is used. None of it is in a project.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use gpui::{App, AppContext as _, Global, Task};
use serde::{Deserialize, Serialize};

use crate::agent::{Access, Effort};
use crate::keymap::Choice;
use crate::layout::{Shape, ViewKind};

/// Where the text of the preferences lies between two starts.
pub trait Keeper: Send + Sync {
    fn read(&self) -> Option<String>;
    /// Blocks and runs on a worker.
    fn write(&self, text: &str) -> Result<(), String>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub snapping: bool,
    /// How long a photo is when it comes to the timeline.
    pub photo_seconds: f64,
    /// The style new captions get. None for the look chosen when they are made.
    pub caption_style: Option<String>,
    /// The preview is as loud as the export will be.
    pub plays_at_target: bool,
    /// Where music and effects were looked for last, by "music" and "sfx".
    pub sound_sources: HashMap<String, String>,
    pub uses_proxies: bool,
    pub shows_environments: bool,
    pub keymap: Choice,
    /// The view and the panels a new window starts with. None after a reset.
    pub panels: Option<Panels>,
    /// The newest first.
    pub agent_choices: Vec<AgentChoice>,
}

/// How the agent works on a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentChoice {
    /// The project's folder.
    pub project: String,
    pub model: Option<String>,
    pub effort: Effort,
    pub access: Access,
}

const MOST_CHOICES: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panels {
    pub view: ViewKind,
    pub shapes: HashMap<ViewKind, Shape>,
}

pub const PHOTO_SECONDS: (f64, f64, f64) = (0.5, 5.0, 60.0);

impl Default for Preferences {
    fn default() -> Self {
        Self {
            snapping: true,
            photo_seconds: PHOTO_SECONDS.1,
            caption_style: None,
            plays_at_target: true,
            sound_sources: HashMap::new(),
            uses_proxies: true,
            shows_environments: false,
            keymap: Choice::default(),
            panels: None,
            agent_choices: Vec::new(),
        }
    }
}

impl Preferences {
    pub fn keep_agent_choice(&mut self, choice: AgentChoice) {
        self.agent_choices
            .retain(|kept| kept.project != choice.project);
        self.agent_choices.insert(0, choice);
        self.agent_choices.truncate(MOST_CHOICES);
    }

    /// A field that doesn't fit is as if it wasn't there.
    fn from_text(text: &str) -> Self {
        let read = serde_json::from_str::<serde_json::Value>(text);
        let Ok(serde_json::Value::Object(fields)) = read else {
            return Self::default();
        };
        let mut kept = serde_json::Map::new();
        for (name, value) in fields {
            kept.insert(name.clone(), value);
            let so_far = serde_json::Value::Object(kept.clone());
            if serde_json::from_value::<Self>(so_far).is_err() {
                kept.remove(&name);
            }
        }
        let read = serde_json::from_value(kept.into());
        let mut read: Self = read.unwrap_or_default();
        let (least, _, most) = PHOTO_SECONDS;
        read.photo_seconds = read.photo_seconds.clamp(least, most);
        read.keymap = read.keymap.cleaned();
        read
    }
}

struct Shared {
    now: Preferences,
    keeper: Arc<dyn Keeper>,
    /// Waits a little, as a drag changes a size many times.
    writes: Option<Task<()>>,
}

impl Shared {
    fn write(now: &Preferences, keeper: &dyn Keeper) {
        let text = serde_json::to_string_pretty(now).map_err(|error| error.to_string());
        if let Err(error) = text.and_then(|text| keeper.write(&text)) {
            eprintln!("The preferences were not kept: {error}");
        }
    }
}

impl Global for Shared {}

const WRITE_AFTER: Duration = Duration::from_millis(400);

pub fn install(keeper: Arc<dyn Keeper>, cx: &mut App) {
    let now = keeper.read().map(|text| Preferences::from_text(&text));
    cx.set_global(Shared {
        now: now.unwrap_or_default(),
        keeper,
        writes: None,
    });
    cx.on_app_quit(|cx| {
        let shared = cx.global_mut::<Shared>();
        if shared.writes.take().is_some() {
            Shared::write(&shared.now, &*shared.keeper);
        }
        async {}
    })
    .detach();
}

pub fn preferences(cx: &App) -> &Preferences {
    &cx.global::<Shared>().now
}

/// Changes them for all windows and writes them down.
pub fn prefer(cx: &mut App, change: impl FnOnce(&mut Preferences)) {
    let mut next = preferences(cx).clone();
    change(&mut next);
    if next == *preferences(cx) {
        return;
    }
    let keeper = cx.global::<Shared>().keeper.clone();
    let (worker, written) = (cx.background_executor().clone(), next.clone());
    let writes = cx.background_spawn(async move {
        worker.timer(WRITE_AFTER).await;
        Shared::write(&written, &*keeper);
    });
    let shared = cx.global_mut::<Shared>();
    shared.now = next;
    shared.writes = Some(writes);
}

/// Calls after every change, for as long as the view lives.
pub fn on_preferences<V: 'static>(
    cx: &mut gpui::Context<V>,
    changed: impl FnMut(&mut V, &mut gpui::Context<V>) + 'static,
) {
    cx.observe_global::<Shared>(changed).detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::{Command, Preset};

    #[test]
    fn what_was_kept_comes_back() {
        let mut kept = Preferences {
            snapping: false,
            photo_seconds: 2.5,
            ..Preferences::default()
        };
        kept.keymap = Choice::of(Preset::Resolve);
        let shapes = ViewKind::ALL.map(|view| (view, Shape::of(view)));
        kept.panels = Some(Panels {
            view: ViewKind::Timeline,
            shapes: shapes.into(),
        });
        let text = serde_json::to_string(&kept).unwrap();
        assert_eq!(Preferences::from_text(&text), kept);
    }

    #[test]
    fn a_field_that_does_not_fit_leaves_the_others() {
        let read = Preferences::from_text(
            r#"{"snapping":"no","photoSeconds":900,"keymap":{"preset":"premiere"},"new":1}"#,
        );
        assert!(read.snapping);
        assert_eq!(read.photo_seconds, 60.0);
        assert_eq!(read.keymap.command("⌘K"), Some(Command::Split));
        assert_eq!(Preferences::from_text("{ half"), Preferences::default());
    }
}
