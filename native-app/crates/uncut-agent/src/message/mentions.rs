//! The `<context>` block of a message: what each `@label` of the user's words points at.

use std::collections::HashSet;
use std::sync::Arc;

use uncut_compat::number::{round, to_fixed, to_text};
use uncut_compat::text::trim;
use uncut_core::{Layout, Timeline};
use uncut_model::{Item, Project, Track};
use uncut_protocol::agent::{Mention, MentionKind};

use super::names::{clip, effect_name, item_name, media_of, one_line, transition_name};
use crate::js::{head, patterns};

patterns! {
    LINES_AND_ANGLES = r"[\r\n<>]+";
    SPACES = r"\s+";
}

/// A label as it may stand in a prompt: one line without angle brackets.
pub fn safe_label(label: &str) -> String {
    let label = LINES_AND_ANGLES.replace_all(label, " ");
    let label = SPACES.replace_all(&label, " ");
    match head(trim(&label), 120) {
        label if label.is_empty() => "item".to_string(),
        label => label,
    }
}

pub fn block(project: &Arc<Project>, mentions: &[Mention]) -> String {
    if mentions.is_empty() {
        return String::new();
    }
    let place = Place {
        project,
        layout: Layout::new(&project.tracks),
        fps: project.canvas.fps,
    };
    let mut known = HashSet::new();
    let mut lines = Vec::new();
    for mention in mentions {
        let label = safe_label(&mention.label);
        let start = mention.range.map(|range| range.start);
        let key = (
            mention.kind as u8,
            mention.id.clone(),
            label.clone(),
            start,
            mention.frame,
        );
        if known.insert(key) {
            lines.push(format!("@{label} = {}", place.describe(mention)));
        }
    }
    format!(
        "<context>\nWhat the user's @labels point at (use the ids in tools; say the names to the user):\n{}\n</context>",
        lines.join("\n")
    )
}

struct Place<'a> {
    project: &'a Arc<Project>,
    layout: Layout,
    fps: f64,
}

struct Found<'a> {
    track: &'a Track,
    index: usize,
    item: &'a Item,
    start: f64,
}

impl Place<'_> {
    fn seconds(&self, frame: f64) -> String {
        format!("{} s", to_fixed(frame / self.fps, 2))
    }

    fn describe(&self, mention: &Mention) -> String {
        match mention.kind {
            MentionKind::Media => self.media(mention),
            MentionKind::Item => self.item(mention),
            MentionKind::Moment => {
                let frame = mention.frame.unwrap_or(0) as f64;
                let what = self.at(frame, frame + 1.0);
                let seconds = self.seconds(frame);
                format!("the moment at frame {} ({seconds}): {what}", to_text(frame))
            }
            MentionKind::Range => {
                let range = mention
                    .range
                    .map(|range| (range.start as f64, range.end as f64));
                let (start, end) = range.unwrap_or_default();
                format!(
                    "the stretch from frame {} to {} ({}–{}, end not included): {}",
                    to_text(start),
                    to_text(end),
                    self.seconds(start),
                    self.seconds(end),
                    self.at(start, end.max(start + 1.0))
                )
            }
            MentionKind::Region => self.region(mention),
            MentionKind::Effect => self.effect(mention),
            MentionKind::Transition => self.transition(mention),
            MentionKind::Track => self.track(mention),
            MentionKind::Marker => self.marker(mention),
        }
    }

    fn picked(&self, mention: &Mention) -> String {
        let range = mention.range.map(|range| {
            let (start, end) = (
                self.seconds(range.start as f64),
                self.seconds(range.end as f64),
            );
            format!(", frames {}–{} ({start}–{end})", range.start, range.end)
        });
        let frame = mention
            .frame
            .map(|frame| format!(", picked at frame {frame} ({})", self.seconds(frame as f64)));
        range.unwrap_or_default() + &frame.unwrap_or_default()
    }

    fn items(&self) -> impl Iterator<Item = Found<'_>> {
        let tracks = self.project.tracks.iter().enumerate();
        tracks.flat_map(|(at, track)| {
            let starts = self.layout.starts(at);
            let items = track.items.iter().zip(starts).enumerate();
            items.map(move |(index, (item, start))| Found {
                track,
                index,
                item,
                start: *start,
            })
        })
    }

    fn find(&self, id: &str) -> Option<Found<'_>> {
        self.items().find(|found| found.item.id == id)
    }

    /// The items that play a media, as "cam-b (track main, 17.30 s)".
    fn uses(&self, media: &str, except: Option<&str>) -> Vec<String> {
        let uses = self.items().filter(|found| {
            found.item.media.as_deref() == Some(media) && Some(found.item.id.as_str()) != except
        });
        uses.map(|found| {
            let start = self.seconds(found.start);
            format!("{} (track {}, {start})", found.item.id, found.track.id)
        })
        .collect()
    }

    fn media(&self, mention: &Mention) -> String {
        let id = &mention.id;
        let Some(media) = self.project.media.iter().find(|media| media.id == *id) else {
            return format!("media {id} (no longer in the project)");
        };
        let uses = self.uses(id, None);
        let probe = media.probe.as_ref();
        let length = probe
            .and_then(|probe| probe.frames)
            .filter(|frames| *frames != 0.0);
        let width = probe
            .and_then(|probe| probe.width)
            .filter(|width| *width != 0.0);
        let size = width.map(|width| {
            let height = probe.and_then(|probe| probe.height);
            let height = height.map_or("undefined".to_string(), to_text);
            format!("{}x{height}", to_text(width))
        });
        let facts = [
            media.kind.as_str().to_string(),
            length
                .map(|frames| self.seconds(frames))
                .unwrap_or_default(),
            size.unwrap_or_default(),
            match uses.len() {
                0 => "not on the timeline".to_string(),
                count => format!("used {count}x on the timeline"),
            },
        ];
        let every = if uses.len() > 1 {
            format!(
                "; it plays in {}: a change asked for it goes to every one of them unless the user names one",
                list(&uses)
            )
        } else {
            String::new()
        };
        format!(
            "media {id} ({}){}{every}",
            joined(&facts, ", "),
            self.picked(mention)
        )
    }

    fn item(&self, mention: &Mention) -> String {
        let Some(Found { track, item, .. }) = self.find(&mention.id) else {
            return format!("item {} (no longer on the timeline)", mention.id);
        };
        let media = media_of(self.project, item.media.as_deref());
        let name = Some(&track.name).filter(|name| !name.is_empty() && **name != track.id);
        let name = name.map(|name| format!(" \"{name}\"")).unwrap_or_default();
        let words = item.text.as_ref().map(|text| clip(&one_line(text), 60));
        let facts = [
            format!("{} on track {}{name}", item.item_type, track.id),
            media
                .map(|media| format!("media {}", media.id))
                .unwrap_or_default(),
            words
                .map(|words| format!("text \"{words}\""))
                .unwrap_or_default(),
        ];
        let others = media.map(|media| (media, self.uses(&media.id, Some(&item.id))));
        let siblings = match others.filter(|(_, others)| !others.is_empty()) {
            None => String::new(),
            Some((_, others)) if item.name.as_ref().is_some_and(|name| !name.is_empty()) => {
                format!("; the same media also plays in {}", list(&others))
            }
            Some((media, others)) => format!(
                "; its chip names the media \"{}\", which also plays in {}: a change asked for it goes to all of them unless the user means only this clip",
                media.name,
                list(&others)
            ),
        };
        let facts = joined(&facts, ", ");
        format!(
            "item {} ({facts}){}{siblings}",
            item.id,
            self.picked(mention)
        )
    }

    /// An effect's id is that of its item, "/" and the module.
    fn effect(&self, mention: &Mention) -> String {
        let parts = mention
            .id
            .rsplit_once('/')
            .filter(|(item, _)| !item.is_empty());
        let Some((id, module)) = parts else {
            return format!("effect {} (no longer there)", mention.id);
        };
        let found = self.find(id);
        let effect = found.as_ref().and_then(|found| {
            let mut effects = found.item.effects.iter().flatten();
            effects.find(|effect| effect.module == module)
        });
        let (Some(Found { track, item, .. }), Some(effect)) = (found.as_ref(), effect) else {
            return format!("effect {module} on item {id} (no longer there)");
        };
        let name = effect_name(module)
            .map(|name| format!(" \"{name}\""))
            .unwrap_or_default();
        let off = if effect.bypass == Some(true) {
            ", switched off"
        } else {
            ""
        };
        let of = clip(&item_name(self.project, item), 40);
        format!(
            "effect {module}{name} on item {} ({} \"{of}\" on track {}{off})",
            item.id, item.item_type, track.id
        )
    }

    fn transition(&self, mention: &Mention) -> String {
        let found = self.find(&mention.id);
        let transition = found
            .as_ref()
            .and_then(|found| found.item.transition_in.as_ref());
        let (Some(found), Some(transition)) = (found.as_ref(), transition) else {
            return format!("the transition into item {} (no longer there)", mention.id);
        };
        let before = found
            .index
            .checked_sub(1)
            .map(|index| &found.track.items[index].id);
        let before = before
            .map(|id| format!(" from item {id}"))
            .unwrap_or_default();
        let id = &found.item.id;
        format!(
            "transition {} \"{}\" ({} frames) into item {id}{before} on track {}, at frame {} ({}); change it with set_transition on item {id}",
            transition.module,
            transition_name(&transition.module),
            to_text(transition.duration),
            found.track.id,
            to_text(found.start),
            self.seconds(found.start),
        )
    }

    fn track(&self, mention: &Mention) -> String {
        let id = &mention.id;
        let Some(track) = self.project.tracks.iter().find(|track| track.id == *id) else {
            return format!("track {id} (no longer in the project)");
        };
        let role = track
            .role
            .map(|role| format!(", {role}"))
            .unwrap_or_default();
        let count = track.items.len();
        let plural = if count == 1 { "" } else { "s" };
        format!("track {id} ({}{role}, {count} item{plural})", track.kind)
    }

    fn marker(&self, mention: &Mention) -> String {
        let of_id = || {
            let id = mention.id.strip_prefix("frame:").unwrap_or(&mention.id);
            uncut_compat::json::to_number(&id.into())
        };
        let frame = mention.frame.map_or_else(of_id, |frame| frame as f64);
        if frame.is_finite() && frame >= 0.0 {
            format!(
                "marker at frame {} ({})",
                to_text(frame),
                self.seconds(frame)
            )
        } else {
            "a marker (its frame is unknown)".to_string()
        }
    }

    /// Every item that plays in these frames, the top track first.
    fn at(&self, from: f64, to: f64) -> String {
        let playing = self
            .items()
            .filter(|found| found.start < to && found.start + found.item.duration > from);
        let found: Vec<_> = playing
            .map(
                |Found {
                     track, item, start, ..
                 }| {
                    let words = item.text.as_ref().filter(|text| !trim(text).is_empty());
                    let words = words.map(|text| format!(" \"{}\"", clip(&one_line(text), 60)));
                    let name = item_name(self.project, item);
                    let name = (words.is_none() && name != item.id)
                        .then(|| format!(" \"{}\"", clip(&name, 40)));
                    format!(
                        "{} ({}{}{}, track {}{}, frames {}–{})",
                        item.id,
                        item.item_type,
                        name.unwrap_or_default(),
                        words.unwrap_or_default(),
                        track.id,
                        if track.hidden == Some(true) {
                            ", hidden"
                        } else {
                            ""
                        },
                        to_text(start),
                        to_text(start + item.duration)
                    )
                },
            )
            .collect();
        if found.is_empty() {
            return "nothing on the timeline there".to_string();
        }
        let more = match found.len().saturating_sub(12) {
            0 => String::new(),
            more => format!("; and {more} more"),
        };
        let first = found
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        format!("on the timeline there: {first}{more}")
    }

    /// The rectangle the user dragged over the picture, and what is drawn in it.
    fn region(&self, mention: &Mention) -> String {
        let (width, height) = (self.project.canvas.width, self.project.canvas.height);
        let area = mention.area.map(|area| {
            let [x, y, w, h] = [area.x, area.y, area.w, area.h].map(|side| side as f64);
            [x, y, x + w, y + h]
        });
        let [left, top, right, bottom] = area.unwrap_or([0.0, 0.0, width, height]);
        let (x0, y0) = (round(left).max(0.0), round(top).max(0.0));
        let (x1, y1) = (round(right).min(width), round(bottom).min(height));
        let share = |side: f64, of: f64| to_text(round(side / of * 100.0));
        let place = format!(
            "x {}–{}, y {}–{} of the {}x{} canvas ({}–{}% across, {}–{}% down)",
            to_text(x0),
            to_text(x1),
            to_text(y0),
            to_text(y1),
            to_text(width),
            to_text(height),
            share(x0, width),
            share(x1, width),
            share(y0, height),
            share(y1, height)
        );
        let range = mention
            .range
            .map(|range| (range.start as f64, range.end as f64));
        let (from, to) = match range {
            Some((start, end)) => (start, end.max(start + 1.0)),
            None => {
                let frame = mention.frame.unwrap_or(0) as f64;
                (frame, frame + 1.0)
            }
        };
        let when = match range {
            Some(_) => format!(
                "over frames {}–{} ({}–{}, end not included)",
                to_text(from),
                to_text(to),
                self.seconds(from),
                self.seconds(to)
            ),
            None => format!("at frame {} ({})", to_text(from), self.seconds(from)),
        };
        let what = self.drawn_in([x0, y0, x1, y1], from, to);
        format!(
            "an area of the picture the user marked: {place}, {when}; {what}. render_frames there shows it; change what's in that area (and only for that time) unless they say otherwise"
        )
    }

    /// Looked at in the first, the middle and the last frame.
    fn drawn_in(&self, [x0, y0, x1, y1]: [f64; 4], from: f64, to: f64) -> String {
        let timeline = Timeline::new(self.project);
        let (mut inside, mut shown) = (Vec::new(), Vec::new());
        let mut frames = vec![from, ((from + to - 1.0) / 2.0).floor(), to - 1.0];
        frames.dedup();
        let visuals = frames
            .into_iter()
            .flat_map(|frame| timeline.visuals_at(frame));
        for visual in visuals {
            if visual.opacity <= 0.0 || visual.item.id.starts_with("dip:") {
                continue;
            }
            let name = item_name(self.project, &visual.item);
            let name = Some(name).filter(|name| *name != visual.item.id);
            let name = name
                .map(|name| format!(" \"{}\"", clip(&name, 40)))
                .unwrap_or_default();
            let item = &visual.item;
            let words = format!(
                "{} ({}{name}, track {})",
                item.id, item.item_type, visual.track.id
            );
            let list = match &visual.clip_box {
                None => &mut shown,
                Some(clip_box) => {
                    let area = &clip_box.area;
                    let is_inside =
                        area.x < x1 && area.x + area.w > x0 && area.y < y1 && area.y + area.h > y0;
                    if !is_inside {
                        continue;
                    }
                    &mut inside
                }
            };
            if !list.contains(&words) {
                list.push(words);
            }
        }
        shown.retain(|words| !inside.contains(words));
        let first = |list: &[String], count: usize| {
            list.iter()
                .take(count)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        };
        let inside = match inside.is_empty() {
            true => "no clip's box is in it".to_string(),
            false => format!("drawn in it: {}", first(&inside, 8)),
        };
        if shown.is_empty() {
            return inside;
        }
        let shown = first(&shown, 6);
        format!("{inside}; also on screen (texts and graphics, place not measured): {shown}")
    }
}

fn list(uses: &[String]) -> String {
    match uses.len().saturating_sub(12) {
        0 => uses.join(", "),
        more => format!("{} and {more} more", uses[..12].join(", ")),
    }
}

fn joined(parts: &[String], separator: &str) -> String {
    let parts: Vec<_> = parts
        .iter()
        .filter(|part| !part.is_empty())
        .cloned()
        .collect();
    parts.join(separator)
}
