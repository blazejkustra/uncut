use std::collections::HashSet;

use serde_json::Value;
use uncut_compat::number::round;
use uncut_compat::text::trim;
use uncut_model::{
    Frame, Id, JsonField, Object, Op, Project, Section, SectionState, UpdateProject,
};

use crate::layout::Layout;

const MAX_NOTE_LENGTH: usize = 500;

/// The ops that change which sections are marked, and what the history says about them.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionPlan {
    pub ops: Vec<Op>,
    pub summary: &'static str,
}

impl SectionPlan {
    fn new(mut sections: Vec<Section>, summary: &'static str) -> Self {
        sections.sort_by(|a, b| a.start.total_cmp(&b.start));
        let sections = if sections.is_empty() {
            Value::Null
        } else {
            sections.to_value()
        };
        let mut set = Object::new();
        set.insert("sections".to_owned(), sections);
        Self {
            ops: vec![UpdateProject::new(set).into()],
            summary,
        }
    }
}

/// New ids for sections.
struct Ids(HashSet<Id>);

impl Ids {
    fn of(project: &Project) -> Self {
        let sections = project.sections.iter().flatten();
        Self(sections.map(|section| section.id.clone()).collect())
    }

    fn next(&mut self) -> Id {
        let mut number = 1;
        while !self.0.insert(format!("section-{number}")) {
            number += 1;
        }
        format!("section-{number}")
    }
}

/// Locks the frames between two, or marks them for the agent to redo. What they cover of other
/// sections is taken out of those. The id of the new section comes with the plan.
pub fn mark_section(
    project: &Project,
    frames: (Frame, Frame),
    state: SectionState,
    note: &str,
) -> Result<(Id, SectionPlan), &'static str> {
    let start = round(frames.0.min(frames.1)).max(0.0);
    let end = round(frames.0.max(frames.1));
    if end <= start {
        return Err("Mark a stretch first: set In and Out (I and O) around it.");
    }
    let mut ids = Ids::of(project);
    let mut sections = sections_beside(project, (start, end), &mut ids);
    let id = ids.next();
    let mut section = Section::new(id.clone(), start, end, state);
    let note = first_units(trim(note), MAX_NOTE_LENGTH);
    section.note = Some(note.to_owned()).filter(|note| !note.is_empty());
    sections.push(section);
    let summary = match state {
        SectionState::Locked => "Locked a section",
        SectionState::Redo => "Marked a section to redo",
    };
    Ok((id, SectionPlan::new(sections, summary)))
}

/// What is left of the sections outside of a stretch.
fn sections_beside(project: &Project, (start, end): (Frame, Frame), ids: &mut Ids) -> Vec<Section> {
    let mut sections = Vec::new();
    for section in project.sections.iter().flatten() {
        if section.end <= start || section.start >= end {
            sections.push(section.clone());
            continue;
        }
        let begins_before = section.start < start;
        if begins_before {
            sections.push(Section {
                end: start,
                ..section.clone()
            });
        }
        if section.end > end {
            let id = if begins_before {
                ids.next()
            } else {
                section.id.clone()
            };
            sections.push(Section {
                id,
                start: end,
                ..section.clone()
            });
        }
    }
    sections
}

/// Unlocks a section, or takes its mark away.
pub fn remove_section(project: &Project, id: &str) -> Result<SectionPlan, &'static str> {
    let mut sections = project.sections.clone().unwrap_or_default();
    let removed = sections.iter().find(|section| section.id == id);
    let removed = removed.ok_or("That section isn't marked any more.")?;
    let summary = match removed.state {
        SectionState::Locked => "Unlocked a section",
        SectionState::Redo => "Removed a redo mark",
    };
    sections.retain(|section| section.id != id);
    Ok(SectionPlan::new(sections, summary))
}

/// Locks everything that no section covers, so that an agent can only change what is marked.
pub fn lock_rest(project: &Project) -> Result<SectionPlan, &'static str> {
    let sections = project.sections.clone().unwrap_or_default();
    let locked = lock_gaps(project, sections, None, &mut Ids::of(project))?;
    Ok(SectionPlan::new(
        locked,
        "Locked everything not marked to redo",
    ))
}

/// Locks everything outside of a stretch, which can change from then on.
pub fn lock_around(project: &Project, frames: (Frame, Frame)) -> Result<SectionPlan, &'static str> {
    let open = (round(frames.0).max(0.0), round(frames.1));
    let mut ids = Ids::of(project);
    let sections = sections_beside(project, open, &mut ids);
    let locked = lock_gaps(project, sections, Some(open), &mut ids)?;
    Ok(SectionPlan::new(locked, "Locked everything but a section"))
}

fn lock_gaps(
    project: &Project,
    mut sections: Vec<Section>,
    open: Option<(Frame, Frame)>,
    ids: &mut Ids,
) -> Result<Vec<Section>, &'static str> {
    let end = Layout::new(&project.tracks).duration;
    let ranges = sections.iter().map(|section| (section.start, section.end));
    let mut ranges: Vec<_> = ranges.chain(open).collect();
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut added = Vec::new();
    let mut covered: Frame = 0.0;
    for (from, to) in ranges.into_iter().chain([(end, end)]) {
        if from > covered {
            let state = SectionState::Locked;
            added.push(Section::new(ids.next(), covered, from, state));
        }
        covered = covered.max(to);
    }
    if added.is_empty() {
        return Err("Everything is marked already.");
    }
    sections.extend(added);
    Ok(sections)
}

/// The beginning of a text, counted as JavaScript does. A character beyond the limit goes whole.
fn first_units(text: &str, most: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find(|(_, character)| {
        units += character.len_utf16();
        units > most
    });
    end.map_or(text, |(end, _)| &text[..end])
}
