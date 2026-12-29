use std::collections::HashSet;
use std::sync::Arc;

use serde_json::Value;
use uncut_compat::json;
use uncut_compat::number::{round, to_fixed, to_text};
use uncut_compat::text::compare;
use uncut_model::timeline::resolve_starts;
use uncut_model::{
    Frame, Item, ItemType, JsonField, MediaKind, Mixer, Problem, Project, Section, SectionState,
    TimedModule, Track,
};

use super::{Actor, EditError};
use crate::captions::{Card, cards_within};
use crate::keys::{KeyProperty, curve_of};
use crate::nesting::flatten_sequences;
use crate::sound::GainCurve;
use crate::source::media_of;

/// Fields that say nothing about what plays, or that `Played` compares in frames of the timeline.
const NOT_CONTENT: [&str; 16] = [
    "id",
    "name",
    "group",
    "linkedTo",
    "link",
    "locked",
    "start",
    "gap",
    "duration",
    "in",
    "keys",
    "gainKeys",
    "fadeIn",
    "fadeOut",
    "transitionIn",
    "animation",
];

/// Fields of captions that are compared as the cards they make.
const IN_CARDS: [&str; 8] = [
    "source",
    "words",
    "edits",
    "breaks",
    "coversMain",
    "language",
    "translations",
    "shown",
];

/// What an edit did to a section the user locked. Nobody may change what plays there, and an agent
/// may neither unlock it nor change what it plays through.
pub(crate) fn section_problem(
    before: &Arc<Project>,
    after: &Arc<Project>,
    actor: Actor,
) -> Result<Option<Problem>, EditError> {
    let sections = before.sections.as_deref().unwrap_or_default();
    if sections.is_empty() {
        return Ok(None);
    }
    let played_before = flatten_sequences(before)?;
    let played_after = flatten_sequences(after)?;
    let locked = sections.iter().filter(|section| is_locked(section));
    let (kept, unlocked): (Vec<_>, Vec<_>) =
        locked.partition(|section| still_locked(section, after));
    if actor == Actor::Agent
        && let Some(section) = unlocked.first()
    {
        return Ok(Some(unlocked_problem(section)));
    }
    if kept.is_empty() {
        return Ok(None);
    }
    let (before, after) = (played_before, played_after);
    let fps = before.canvas.fps;
    let with_old_speech = Project {
        tracks: before.tracks.clone(),
        ..Project::clone(&after)
    };
    let changed = kept.iter().find(|section| {
        let plays = |project, heard| content(project, heard, section.start, section.end);
        let was = plays(&before, &before);
        was != plays(&after, &after) && was != plays(&after, &with_old_speech)
    });
    if let Some(section) = changed {
        let message = format!(
            "{} are locked, and this would move or change what plays there; edit outside it without shifting it (an overwrite, not a ripple), or unlock it first",
            frames_of(section, fps)
        );
        return Ok(Some(problem(section, message)));
    }
    if actor == Actor::User {
        return Ok(None);
    }
    let changed = kept.iter().find(|section| {
        context(&before, section.start, section.end) != context(&after, section.start, section.end)
    });
    let Some(changed) = changed else {
        return Ok(None);
    };
    let message = format!(
        "{} are locked, and this would change how they look or sound (a track, the master, the canvas or a media file they use); leave those as they are, or ask the user to unlock it",
        frames_of(changed, fps)
    );
    Ok(Some(problem(changed, message)))
}

fn is_locked(section: &Section) -> bool {
    section.state == SectionState::Locked
}

/// Whether the same frames are locked under the same id.
fn still_locked(section: &Section, after: &Project) -> bool {
    let mut sections = after.sections.iter().flatten();
    sections.any(|now| {
        is_locked(now)
            && now.id == section.id
            && now.start == section.start
            && now.end == section.end
    })
}

fn problem(section: &Section, message: String) -> Problem {
    Problem::new(
        "locked-section",
        format!("/sections/{}", section.id),
        message,
    )
}

fn unlocked_problem(section: &Section) -> Problem {
    let message = format!(
        "only the user can unlock or change the locked section {} (frames {}–{}); ask them to",
        section.id,
        to_text(section.start),
        to_text(section.end)
    );
    problem(section, message)
}

fn frames_of(section: &Section, fps: f64) -> String {
    let (start, end) = (section.start, section.end);
    format!(
        "frames {}–{} ({}–{})",
        to_text(start),
        to_text(end),
        clock(start, fps),
        clock(end, fps)
    )
}

/// Minutes and seconds with a tenth.
fn clock(frame: Frame, fps: f64) -> String {
    let seconds = frame / fps;
    let minutes = (seconds / 60.0).floor();
    format!("{}:{:0>4}", to_text(minutes), to_fixed(seconds % 60.0, 1))
}

/// An item that plays in a section.
struct Playing<'a> {
    item: &'a Item,
    track: &'a Track,
    start: Frame,
    /// Of captions, those in the section.
    cards: Vec<Card>,
}

/// `heard` is the project whose speech the captions show.
fn playing<'a>(project: &'a Project, heard: &Project, from: Frame, to: Frame) -> Vec<Playing<'a>> {
    let starts = resolve_starts(&project.tracks);
    let mut playing = Vec::new();
    for track in &project.tracks {
        for item in &track.items {
            let start = starts.get(item.id.as_str()).copied().unwrap_or(0.0);
            let transition = item.transition_in.as_ref();
            let reach = transition.map_or(0.0, |transition| transition.duration);
            let is_outside = start - reach >= to || start + item.duration <= from;
            let cards = if item.item_type == ItemType::Captions {
                cards_within(heard, item, from, to)
            } else {
                Vec::new()
            };
            if !is_outside || !cards.is_empty() {
                playing.push(Playing {
                    item,
                    track,
                    start,
                    cards,
                });
            }
        }
    }
    playing
}

/// What plays in the frames [from, to), as text: two equal ones play the same. Speech outside can
/// group the words of captions anew, which is no change of theirs: with the speech from before an edit
/// as `heard`, only what the edit did to the captions themselves counts.
fn content(project: &Project, heard: &Project, from: Frame, to: Frame) -> String {
    let mut playing = playing(project, heard, from, to);
    playing.sort_by(|a, b| {
        let begin = |playing: &Playing| playing.start.max(from);
        compare(&a.track.id, &b.track.id).then(begin(a).total_cmp(&begin(b)))
    });
    let parts = playing
        .iter()
        .map(|playing| playing.content(project, from, to));
    json::stringify(&parts.collect())
}

impl Playing<'_> {
    /// What the item plays in the section. Keys, fades and moves are given in frames of the timeline,
    /// so a trim, a split or a ripple that leaves the section as it was gives the same.
    fn content(&self, project: &Project, from: Frame, to: Frame) -> Value {
        let Self { item, start, .. } = *self;
        let end = start + item.duration;
        if start.is_nan() {
            return Value::Null;
        }
        let (first, last) = (start.max(from), end.min(to));
        let slot = |name: &str| item.animation.as_ref()?.get(name);
        let into = slot("in").filter(|module| start + module.duration > from);
        let out = slot("out").filter(|module| end - module.duration < to);
        let transition = item.transition_in.as_ref().filter(|transition| {
            start - transition.duration < to && start + transition.duration > from
        });
        let fade_in = item
            .fade_in
            .filter(|fade| *fade > 0.0 && start + fade > from);
        let fade_out = item.fade_out.filter(|fade| *fade > 0.0 && end - fade < to);
        Value::Array(vec![
            Value::from(self.track.id.as_str()),
            numbers([first, last]),
            self.moment(project, first),
            self.fields(),
            self.cards.iter().map(card_content).collect(),
            box_values(project, item, start, first, last),
            volume_values(item, start, first, last),
            fade_in.map_or(Value::Null, |fade| numbers([start, start + fade])),
            fade_out.map_or(Value::Null, |fade| numbers([end - fade, end])),
            module_at(into, start),
            module_at(out, end),
            module_at(slot("loop"), start),
            module_at(transition, start),
        ])
    }

    /// The frame of its media, or of its own time, at a frame of the timeline.
    fn moment(&self, project: &Project, frame: Frame) -> Value {
        let item = self.item;
        let media = media_of(project, item);
        let has_moment = item.item_type == ItemType::Graphic
            || media.map_or(item.in_frame.is_some(), |media| {
                media.kind != MediaKind::Image
            });
        if !has_moment {
            return Value::Null;
        }
        let moment = item.in_frame.unwrap_or(0.0) + item.source_frames(frame - self.start);
        json::number(round(moment * 1000.0) / 1000.0)
    }

    fn fields(&self) -> Value {
        let is_captions = self.item.item_type == ItemType::Captions;
        let Value::Object(mut fields) = self.item.to_value() else {
            return Value::Null;
        };
        fields.retain(|key, _| {
            let key = key.as_str();
            !NOT_CONTENT.contains(&key) && !(is_captions && IN_CARDS.contains(&key))
        });
        Value::Object(fields)
    }
}

fn numbers(values: impl IntoIterator<Item = f64>) -> Value {
    values.into_iter().map(json::number).collect()
}

fn module_at(module: Option<&TimedModule>, frame: Frame) -> Value {
    module.map_or(Value::Null, |module| {
        Value::Array(vec![module.to_value(), json::number(frame)])
    })
}

fn card_content(card: &Card) -> Value {
    let lines = card.lines.iter().map(|words| Value::from(*words)).collect();
    let words = card.words.iter().map(|word| {
        let text = Value::from(word.text.as_str());
        Value::Array(vec![text, numbers([word.from, word.to])])
    });
    Value::Array(vec![numbers([card.from, card.to]), lines, words.collect()])
}

fn frames_between(first: Frame, last: Frame) -> impl Iterator<Item = Frame> {
    std::iter::successors(Some(first), |frame| Some(frame + 1.0)).take_while(move |f| *f < last)
}

/// What the box keys give on every frame, and the keys of anything else as they are.
fn box_values(project: &Project, item: &Item, start: Frame, first: Frame, last: Frame) -> Value {
    let keys = item.keys.as_deref().unwrap_or_default();
    let fps = project.canvas.fps;
    let values = KeyProperty::ALL.into_iter().map(|property| {
        curve_of(keys, property).map_or(Value::Null, |curve| {
            let frames = frames_between(first, last);
            numbers(frames.map(|frame| short(curve.at(frame - start, fps))))
        })
    });
    let others = keys.iter().filter(|key| !key.extra.is_empty()).map(|key| {
        let mut key = key.clone();
        key.frame += start;
        key.to_value()
    });
    Value::Array(vec![values.collect(), others.collect()])
}

fn volume_values(item: &Item, start: Frame, first: Frame, last: Frame) -> Value {
    let Some(keys) = item.gain_keys.as_deref().filter(|keys| !keys.is_empty()) else {
        return Value::Array(Vec::new());
    };
    let curve = GainCurve::new(Some(keys));
    let frames = frames_between(first, last);
    numbers(frames.map(|frame| short(curve.at(frame - start))))
}

fn short(value: f64) -> f64 {
    round(value * 1e4) / 1e4
}

/// What decides about the look and sound of the frames [from, to) outside the items there, as text:
/// their tracks, which tracks are soloed, the files they play, and the settings of the project.
fn context(project: &Project, from: Frame, to: Frame) -> String {
    let playing = playing(project, project, from, to);
    let used: HashSet<&str> = playing.iter().map(|one| one.track.id.as_str()).collect();
    let media: HashSet<&str> = playing
        .iter()
        .filter_map(|one| one.item.media.as_deref())
        .collect();
    let tracks = project.tracks.iter();
    let tracks = tracks.filter(|track| used.contains(track.id.as_str()));
    let media = project
        .media
        .iter()
        .filter(|file| media.contains(file.id.as_str()));
    let files = media.map(|file| {
        let texts = [file.id.as_str(), file.kind.as_str(), file.path.as_str()];
        texts.into_iter().map(Value::from).collect::<Value>()
    });
    let solo = project.tracks.iter().filter(|track| is_soloed(track));
    let parts = Value::Array(vec![
        tracks.map(|track| track_context(track)).collect(),
        solo.map(|track| Value::from(track.id.as_str())).collect(),
        files.collect(),
        project.canvas.to_value(),
        value_of(project.theme.as_ref()),
        value_of(project.master.as_ref()),
        value_of(project.motion_blur.as_ref()),
    ]);
    json::stringify(&parts)
}

fn value_of(field: Option<&impl JsonField>) -> Value {
    field.map_or(Value::Null, JsonField::to_value)
}

fn is_soloed(track: &Track) -> bool {
    let mixer = track.mixer.as_ref();
    mixer.is_some_and(|mixer| mixer.solo == Some(true))
}

fn track_context(track: &Track) -> Value {
    let mixer = track.mixer.clone().map(|mixer| Mixer {
        solo: None,
        linked_to: None,
        ..mixer
    });
    Value::Array(vec![
        Value::from(track.id.as_str()),
        Value::from(track.hidden == Some(true)),
        value_of(mixer.as_ref()),
    ])
}
