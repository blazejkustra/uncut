//! What this Mac remembers about how Uncut is used. None of it is in a project.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use uncut_core::plan::DefaultLengths;
use uncut_model::Id;

use crate::agent::{Access, Effort};
use crate::keymap::Choice;
use crate::layout::{Shape, ViewKind};
use crate::shell::{KeptExport, Rail};
use crate::timeline::geometry::LaneSize;
use crate::window_size::WindowSizes;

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
    pub text_seconds: f64,
    /// The sections of the Inspector that are closed, by name.
    pub closed_sections: BTreeSet<String>,
    /// The media are a list in place of tiles.
    pub lists_media: bool,
    /// The preview shows the frame under the pointer over the lanes.
    pub skimming: bool,
    /// How long a new transition is. None for the length each one has of its own.
    pub transition_seconds: Option<f64>,
    /// The newest first.
    pub lane_heights: Vec<LaneHeights>,
    /// The style new captions get. None for the look chosen when they are made.
    pub caption_style: Option<String>,
    /// The preview is as loud as the export will be.
    pub plays_at_target: bool,
    /// Where music and effects were looked for last, by "music" and "sfx".
    pub sound_sources: HashMap<String, String>,
    /// The tiles of the Titles section that were put away.
    pub hidden_titles: Vec<String>,
    /// The families picked last, the newest first.
    pub recent_fonts: Vec<String>,
    pub uses_proxies: bool,
    pub shows_environments: bool,
    pub keymap: Choice,
    /// The view and the panels a new window starts with. None after a reset.
    pub panels: Option<Panels>,
    pub window_sizes: WindowSizes,
    pub rail: Rail,
    /// The folders of projects whose History was open last, the newest first.
    pub shows_history: Vec<String>,
    /// The newest first.
    pub exports: Vec<ProjectExport>,
    pub export_folder: Option<String>,
    /// The newest first.
    pub agent_choices: Vec<AgentChoice>,
    /// The ids of the models that the menu lists first.
    pub favourite_models: Vec<String>,
    pub recording: crate::recording::Choice,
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

/// How a project was exported last.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectExport {
    /// The project's folder.
    pub project: String,
    pub choices: KeptExport,
}

/// How tall the lanes of a project are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LaneHeights {
    /// The project's folder.
    pub project: String,
    pub size: LaneSize,
    /// Of the tracks that were made taller or lower.
    pub own: HashMap<Id, f32>,
}

const MOST_CHOICES: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Panels {
    pub view: ViewKind,
    pub shapes: HashMap<ViewKind, Shape>,
}

pub const PHOTO_SECONDS: (f64, f64, f64) = (0.5, 5.0, 60.0);
pub const TEXT_SECONDS: (f64, f64, f64) = (0.5, 3.0, 60.0);
pub const TRANSITION_SECONDS: [f64; 4] = [0.25, 0.5, 1.0, 1.5];

/// Made for product videos, which few films are.
const HIDDEN_TITLES: [&str; 5] = [
    "component.device-frame",
    "component.code-block",
    "component.terminal",
    "component.agent-log",
    "component.compare-table",
];

impl Default for Preferences {
    fn default() -> Self {
        Self {
            snapping: true,
            photo_seconds: PHOTO_SECONDS.1,
            text_seconds: TEXT_SECONDS.1,
            closed_sections: ["Adjust", "Animation", "Track"].map(str::to_string).into(),
            lists_media: false,
            skimming: true,
            transition_seconds: None,
            lane_heights: Vec::new(),
            caption_style: None,
            plays_at_target: true,
            sound_sources: HashMap::new(),
            recent_fonts: Vec::new(),
            hidden_titles: HIDDEN_TITLES.map(str::to_string).into(),
            uses_proxies: true,
            shows_environments: false,
            keymap: Choice::default(),
            panels: None,
            window_sizes: WindowSizes::default(),
            rail: Rail::default(),
            shows_history: Vec::new(),
            exports: Vec::new(),
            export_folder: None,
            agent_choices: Vec::new(),
            favourite_models: Vec::new(),
            recording: crate::recording::Choice::default(),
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

    pub fn export_of(&self, project: &str) -> Option<&KeptExport> {
        let kept = self.exports.iter().find(|kept| kept.project == project);
        kept.map(|kept| &kept.choices)
    }

    pub fn keep_export(&mut self, export: ProjectExport) {
        self.exports.retain(|kept| kept.project != export.project);
        self.exports.insert(0, export);
        self.exports.truncate(MOST_CHOICES);
    }

    pub fn keep_history_open(&mut self, project: String, is_open: bool) {
        self.shows_history.retain(|kept| *kept != project);
        if is_open {
            self.shows_history.insert(0, project);
            self.shows_history.truncate(MOST_CHOICES);
        }
    }

    pub fn keep_lane_heights(&mut self, heights: LaneHeights) {
        self.lane_heights
            .retain(|kept| kept.project != heights.project);
        let is_usual = heights.own.is_empty() && heights.size == LaneSize::default();
        if !is_usual {
            self.lane_heights.insert(0, heights);
            self.lane_heights.truncate(MOST_CHOICES);
        }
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
        let (least, _, most) = TEXT_SECONDS;
        read.text_seconds = read.text_seconds.clamp(least, most);
        let is_offered = |seconds: &f64| TRANSITION_SECONDS.contains(seconds);
        read.transition_seconds = read.transition_seconds.filter(is_offered);
        read.keymap = read.keymap.cleaned();
        read
    }
}

struct Shared {
    now: Preferences,
    writer: Arc<Writer>,
    /// How often they changed since the start.
    changes: u64,
    /// The next write has the changes until then.
    is_write_due: Cell<bool>,
}

/// Writes one state at a time, and none that is older than what is written.
struct Writer {
    keeper: Arc<dyn Keeper>,
    /// The change up to which all is written.
    written: Mutex<u64>,
}

impl Writer {
    fn write(&self, now: &Preferences, change: u64) {
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if change <= *written {
            return;
        }
        let text = serde_json::to_string_pretty(now).map_err(|error| error.to_string());
        match text.and_then(|text| self.keeper.write(&text)) {
            Ok(()) => *written = change,
            Err(error) => eprintln!("The preferences were not kept: {error}"),
        }
    }
}

impl Global for Shared {}

/// Counts from the first change, as a drag changes a size many times.
const WRITE_AFTER: Duration = Duration::from_millis(400);

pub fn new_lengths(cx: &App) -> DefaultLengths {
    let now = preferences(cx);
    DefaultLengths {
        still: now.photo_seconds,
        text: now.text_seconds,
    }
}

pub fn install(keeper: Arc<dyn Keeper>, cx: &mut App) {
    let now = keeper.read().map(|text| Preferences::from_text(&text));
    cx.set_global(Shared {
        now: now.unwrap_or_default(),
        writer: Arc::new(Writer {
            keeper,
            written: Mutex::new(0),
        }),
        changes: 0,
        is_write_due: Cell::new(false),
    });
    cx.on_app_quit(|cx| {
        let shared = cx.global::<Shared>();
        shared.writer.write(&shared.now, shared.changes);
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
    let shared = cx.global_mut::<Shared>();
    shared.now = next;
    shared.changes += 1;
    if !shared.is_write_due.replace(true) {
        write_soon(cx);
    }
}

fn write_soon(cx: &App) {
    cx.spawn(async move |cx| {
        let worker = cx.background_executor().clone();
        worker.timer(WRITE_AFTER).await;
        let (now, change, writer) = cx.update(|cx| {
            let shared = cx.global::<Shared>();
            shared.is_write_due.set(false);
            (shared.now.clone(), shared.changes, shared.writer.clone())
        });
        let write = async move { writer.write(&now, change) };
        worker.spawn(write).await;
    })
    .detach();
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
    use std::sync::mpsc::{Receiver, Sender, channel};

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

    /// Its first write goes on until it is told to end.
    struct SlowKeeper {
        kept: Mutex<Vec<String>>,
        started: Sender<()>,
        may_end: Mutex<Receiver<()>>,
    }

    impl Keeper for SlowKeeper {
        fn read(&self) -> Option<String> {
            None
        }

        fn write(&self, text: &str) -> Result<(), String> {
            if self.kept.lock().unwrap().is_empty() {
                self.started.send(()).unwrap();
                self.may_end.lock().unwrap().recv().unwrap();
            }
            self.kept.lock().unwrap().push(text.to_owned());
            Ok(())
        }
    }

    #[test]
    fn a_slow_write_ends_before_a_newer_one_and_an_older_one_never_follows() {
        let (started, has_started) = channel();
        let (end, may_end) = channel();
        let keeper = Arc::new(SlowKeeper {
            kept: Mutex::default(),
            started,
            may_end: Mutex::new(may_end),
        });
        let writer = Writer {
            keeper: keeper.clone(),
            written: Mutex::new(0),
        };
        let lasting = |seconds| Preferences {
            photo_seconds: seconds,
            ..Preferences::default()
        };
        std::thread::scope(|scope| {
            scope.spawn(|| writer.write(&lasting(1.0), 1));
            has_started.recv().unwrap();
            scope.spawn(|| writer.write(&lasting(3.0), 3));
            std::thread::sleep(Duration::from_millis(50));
            end.send(()).unwrap();
        });
        writer.write(&lasting(2.0), 2);
        let kept = keeper.kept.lock().unwrap();
        let seconds = kept
            .iter()
            .map(|text| Preferences::from_text(text).photo_seconds);
        assert_eq!(seconds.collect::<Vec<_>>(), [1.0, 3.0]);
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
