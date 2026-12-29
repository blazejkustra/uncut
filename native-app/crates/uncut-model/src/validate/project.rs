use std::collections::HashSet;

use serde_json::Value;
use uncut_compat::json::{self, Object};
use uncut_compat::number;

use super::graphics::told;
use super::{PROJECT_SCHEMA, detail_text, params_problems, path_or_root};
use crate::fields::JsonField;
use crate::module::{Module, Modules};
use crate::nesting::sequence_problems;
use crate::problem::Problem;
use crate::project::{
    Frame, Id, Item, ItemType, ModuleUse, Project, Scene, Section, TimedModule, Track, TrackKind,
};
use crate::shader::{SHADER_EFFECT, shader_problems, shader_value_problems};
use crate::timeline::{project_duration, timeline_problems};

/// Everything wrong with a project, in the order the TypeScript core gives it. The value must come
/// from `uncut_compat::json::parse`.
pub fn validate_project(input: &Value, modules: &Modules) -> Vec<Problem> {
    let issues = PROJECT_SCHEMA.issues(input);
    if !issues.is_empty() {
        return issues
            .into_iter()
            .map(|issue| {
                let message = told(issue.message, input.pointer(&issue.path));
                let message = message + &detail_text(&issue.detail);
                Problem::new("schema", path_or_root(issue.path), message)
            })
            .collect();
    }
    match Project::from_value(input.clone()) {
        Ok(project) => validate_rules(&project, modules),
        Err(error) => vec![Problem::new("schema", error.path, error.expected)],
    }
}

/// What the schema can't say about a project that fits it.
pub fn validate_rules(project: &Project, modules: &Modules) -> Vec<Problem> {
    validate_one_timeline(project, modules, |project| {
        sequence_problems(project, |timeline| {
            validate_one_timeline(timeline, modules, |_| Vec::new())
        })
    })
}

fn validate_one_timeline(
    project: &Project,
    modules: &Modules,
    sequences: impl Fn(&Project) -> Vec<Problem>,
) -> Vec<Problem> {
    let mut checker = Checker {
        project,
        modules,
        media: project.media.iter().map(|media| &media.id).collect(),
        tracks: project.tracks.iter().map(|track| &track.id).collect(),
        problems: Vec::new(),
    };
    checker.check_ids();
    checker.check_main_track_count();
    checker.check_media_sources();
    for track in &project.tracks {
        checker.check_track(track);
    }
    checker.problems.extend(timeline_problems(project));
    checker.problems.extend(sequences(project));
    let duration = project_duration(&project.tracks);
    checker.check_scenes(duration);
    checker.check_sections();
    checker.check_markers(duration);
    checker.check_master();
    checker.problems
}

struct Checker<'a> {
    project: &'a Project,
    modules: &'a Modules,
    media: HashSet<&'a Id>,
    tracks: HashSet<&'a Id>,
    problems: Vec<Problem>,
}

impl<'a> Checker<'a> {
    fn add(&mut self, code: &'static str, path: impl Into<String>, message: impl Into<String>) {
        self.problems.push(Problem::new(code, path, message));
    }

    fn check_ids(&mut self) {
        let Project {
            media,
            tracks,
            scenes,
            sequences,
            ..
        } = self.project;
        let media = media.iter().map(|media| ("/media", &media.id));
        let track_ids = tracks.iter().map(|track| ("/tracks", &track.id));
        let mut ids: Vec<(String, &Id)> = media
            .chain(track_ids)
            .map(|(folder, id)| (format!("{folder}/{id}"), id))
            .collect();
        for track in tracks {
            let path_of = |item: &Item| format!("/tracks/{}/items/{}", track.id, item.id);
            ids.extend(track.items.iter().map(|item| (path_of(item), &item.id)));
        }
        let scenes = scenes.iter().flatten();
        ids.extend(scenes.map(|scene| (format!("/scenes/{}", scene.id), &scene.id)));
        let sequences = sequences.iter().flatten();
        ids.extend(sequences.map(|one| (format!("/sequences/{}", one.id), &one.id)));

        let mut seen = HashSet::new();
        for (path, id) in ids {
            if !seen.insert(id) {
                let message = format!("id \"{id}\" is used more than once");
                self.add("duplicate-id", path, message);
            }
        }
    }

    fn check_main_track_count(&mut self) {
        let count = self
            .project
            .tracks
            .iter()
            .filter(|track| track.is_main())
            .count();
        if count != 1 {
            let message = format!("expected exactly one main track, found {count}");
            self.add("main-track-count", "/tracks", message);
        }
    }

    /// A module that isn't installed is fine here: what a plugin made still plays without it.
    fn check_media_sources(&mut self) {
        for media in &self.project.media {
            if let Some(source) = &media.source
                && self.modules.get(&source.module).is_some()
            {
                let path = format!("/media/{}/source", media.id);
                self.use_module(&source.module, &["capture-source", "generator"], &path);
            }
        }
    }

    /// The installed module, even when it is of the wrong kind.
    fn use_module(&mut self, id: &str, kinds: &[&str], path: &str) -> Option<&'a Module> {
        let Some(module) = self.modules.get(id) else {
            let message = format!("module \"{id}\" is not installed");
            self.add("unknown-module", path, message);
            return None;
        };
        let kind = module.kind.as_str();
        if !kinds.contains(&kind) {
            let expected = kinds.join(" or ");
            let message = format!("module \"{id}\" is a {kind}, expected {expected}");
            self.add("module-kind", path, message);
        }
        Some(module)
    }

    fn check_params(&mut self, module: Option<&Module>, params: Option<&Object>, path: &str) {
        let Some(module) = module else { return };
        let params = Value::Object(params.cloned().unwrap_or_default());
        self.problems.extend(params_problems(module, &params, path));
    }

    fn check_track(&mut self, track: &'a Track) {
        let path = format!("/tracks/{}", track.id);
        if track.is_main() && track.kind != TrackKind::Video {
            self.add(
                "main-track-kind",
                &path,
                "the main track must be a video track",
            );
        }
        let effects = track
            .mixer
            .iter()
            .filter_map(|mixer| mixer.effects.as_ref());
        for effect in effects.flatten() {
            self.check_mixer_effect(track, effect, &path);
        }
        for (index, item) in track.items.iter().enumerate() {
            let path = format!("{path}/items/{}", item.id);
            self.check_item(track, item, &path);
            if let Some(transition) = &item.transition_in {
                let may_have_limits = track.is_main() && index > 0;
                self.check_transition(transition, may_have_limits, &path);
            }
        }
    }

    fn check_mixer_effect(&mut self, track: &Track, effect: &ModuleUse, path: &str) {
        let module = self.use_module(
            &effect.module,
            &["audio-processor"],
            &format!("{path}/mixer"),
        );
        let params = effect.params.as_ref();
        self.check_params(module, params, &format!("{path}/mixer/{}", effect.module));
        for under in params
            .and_then(|params| params.get("under"))
            .map_or(Vec::new(), texts_of)
        {
            if !self.tracks.contains(&under) {
                let message = format!(
                    "track \"{}\" ({}) ducks under track \"{under}\", which doesn't exist: remove or retarget its audio.duck entry (in the same edit, to delete \"{under}\")",
                    track.name, track.id
                );
                self.add("unknown-track", format!("{path}/mixer"), message);
            }
        }
    }

    fn check_item(&mut self, track: &Track, item: &Item, path: &str) {
        if item.item_type == ItemType::Component {
            let id = item.component.as_deref().unwrap_or_default();
            let module = self.use_module(id, &["component"], path);
            self.check_params(module, item.props.as_ref(), &format!("{path}/props"));
        }
        if let Some(props) = &item.props {
            self.check_references_in(props, &format!("{path}/props"));
        }
        self.check_style(item, path);
        for (slot, animation) in item.animation.iter().flatten() {
            let path = format!("{path}/animation/{slot}");
            let module = self.use_module(&animation.module, &["move"], &path);
            if animation.params.is_some() {
                self.check_params(module, animation.params.as_ref(), &format!("{path}/params"));
            }
        }
        let kind = match track.kind {
            TrackKind::Audio => "audio-processor",
            TrackKind::Video | TrackKind::Text => "effect",
        };
        for effect in item.effects.iter().flatten() {
            self.check_effect(effect, kind, &format!("{path}/effects"));
        }
    }

    /// `{"media": id}` anywhere in a component's props points at a media.
    fn check_references_in(&mut self, object: &Object, path: &str) {
        if let Some(Value::String(id)) = object.get("media")
            && object.len() == 1
            && !self.media.contains(id)
        {
            let message = format!("media \"{id}\" does not exist");
            self.add("unknown-media", path, message);
        }
        for (key, value) in object {
            self.check_media_references(value, &format!("{path}/{key}"));
        }
    }

    fn check_media_references(&mut self, value: &Value, path: &str) {
        match value {
            Value::Object(object) => self.check_references_in(object, path),
            Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    self.check_media_references(item, &format!("{path}/{index}"));
                }
            }
            _ => {}
        }
    }

    fn check_style(&mut self, item: &Item, path: &str) {
        if !matches!(item.item_type, ItemType::Text | ItemType::Captions) {
            return;
        }
        let preset = item.style.as_ref().and_then(|style| style.get("preset"));
        let path = format!("{path}/style");
        match preset {
            Some(Value::String(id)) if !id.is_empty() => {
                self.use_module(id, &["text-style"], &path);
            }
            Some(other) if json::is_truthy(other) => {
                let message = format!("module \"{}\" is not installed", json::to_text(other));
                self.add("unknown-module", path, message);
            }
            _ => {}
        }
    }

    fn check_effect(&mut self, effect: &ModuleUse, kind: &str, path: &str) {
        let module = self.use_module(&effect.module, &[kind], path);
        let path = format!("{path}/{}", effect.module);
        self.check_params(module, effect.params.as_ref(), &path);
        if effect.module == SHADER_EFFECT
            && module.is_some()
            && let Some(params) = &effect.params
        {
            self.check_shader(params, &path);
        }
    }

    /// The shader a clip carries must still pass the checks its drawing relies on.
    fn check_shader(&mut self, params: &Object, path: &str) {
        let (Some(Value::Array(fields)), Some(Value::String(wgsl))) =
            (params.get("fields"), params.get("wgsl"))
        else {
            return;
        };
        let mut sentences = shader_problems(fields, wgsl);
        if let Some(values) = params.get("values") {
            sentences.extend(shader_value_problems(fields, values));
        }
        for sentence in sentences {
            self.add("params", path, format!("{SHADER_EFFECT}: {sentence}"));
        }
    }

    fn check_transition(&mut self, transition: &TimedModule, has_limits: bool, path: &str) {
        let module = self.use_module(
            &transition.module,
            &["transition"],
            &format!("{path}/transitionIn"),
        );
        let Some(limits) = module.and_then(|module| module.transition) else {
            return;
        };
        let is_too_short = transition.duration < limits.min_frames.unwrap_or(1.0);
        let is_too_long = limits
            .max_frames
            .is_some_and(|most| transition.duration > most);
        if has_limits && (is_too_short || is_too_long) {
            let message = format!(
                "{} takes {} to {} frames",
                transition.module,
                shown(limits.min_frames),
                shown(limits.max_frames)
            );
            self.add("transition-length", path, message);
        }
    }

    fn check_scenes(&mut self, duration: Frame) {
        let mut scenes: Vec<&Scene> = self.project.scenes.iter().flatten().collect();
        scenes.sort_by(|a, b| a.start.total_cmp(&b.start));
        for (index, scene) in scenes.iter().enumerate() {
            let path = format!("/scenes/{}", scene.id);
            if scene.end <= scene.start {
                self.add("scene-range", &path, "a scene must end after it starts");
            }
            if scene.end > duration {
                let message = format!(
                    "ends at {}, after the video ends ({})",
                    number::to_text(scene.end),
                    number::to_text(duration)
                );
                self.add("scene-range", &path, message);
            }
            if let Some(previous) = index.checked_sub(1).map(|index| scenes[index])
                && scene.start < previous.end
            {
                self.add(
                    "scene-overlap",
                    &path,
                    format!("overlaps \"{}\"", previous.id),
                );
            }
        }
    }

    fn check_sections(&mut self) {
        let mut sections: Vec<&Section> = self.project.sections.iter().flatten().collect();
        sections.sort_by(|a, b| a.start.total_cmp(&b.start));
        for (index, section) in sections.iter().enumerate() {
            let id = &section.id;
            let path = format!("/sections/{id}");
            if section.end <= section.start {
                self.add("section-range", &path, "a section must end after it starts");
            }
            if sections[..index].iter().any(|earlier| earlier.id == *id) {
                self.add(
                    "duplicate-id",
                    &path,
                    format!("section id \"{id}\" is used twice"),
                );
            }
            if let Some(previous) = index.checked_sub(1).map(|index| sections[index])
                && section.start < previous.end
            {
                self.add(
                    "section-overlap",
                    &path,
                    format!("overlaps \"{}\"", previous.id),
                );
            }
        }
    }

    fn check_markers(&mut self, duration: Frame) {
        for marker in self.project.markers.iter().flatten() {
            if marker.frame > duration {
                let message = format!(
                    "marker at {} is after the video ends ({})",
                    number::to_text(marker.frame),
                    number::to_text(duration)
                );
                self.add("marker-range", "/markers", message);
            }
        }
    }

    fn check_master(&mut self) {
        let effects = self
            .project
            .master
            .iter()
            .filter_map(|master| master.effects.as_ref());
        for effect in effects.flatten() {
            let module = self.use_module(&effect.module, &["audio-processor"], "/master/effects");
            let path = format!("/master/effects/{}", effect.module);
            self.check_params(module, effect.params.as_ref(), &path);
        }
    }
}

/// The values `for (const value of values)` goes through, as texts: a text gives its characters.
fn texts_of(values: &Value) -> Vec<String> {
    match values {
        Value::Array(values) => values.iter().map(json::to_text).collect(),
        Value::String(text) => text.chars().map(String::from).collect(),
        _ => Vec::new(),
    }
}

fn shown(limit: Option<f64>) -> String {
    limit.map_or_else(|| "undefined".to_string(), number::to_text)
}
