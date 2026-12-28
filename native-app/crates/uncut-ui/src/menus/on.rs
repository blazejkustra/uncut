use std::sync::Arc;

use gpui::{App, Pixels, Point};
use uncut_model::{Id, Media, Section, Track};

use crate::desk::Models;
use crate::timeline::board::{Board, Clip, Gap};
use crate::timeline::plan::Reach;

/// What a menu, a key or the menu bar works on.
#[derive(Clone, Default)]
pub struct On {
    /// Items linked to each other count as the one that was pointed at.
    pub items: Vec<Id>,
    pub selected: Vec<Id>,
    /// What goes with the selected ones when they're deleted.
    pub reach: Reach,
    pub playhead: f64,
    /// Under the pointer, else the playhead.
    pub frame: f64,
    /// Where the menu opened, in the window.
    pub at: Point<Pixels>,
    pub track: Option<Id>,
    pub gap: Option<Gap>,
    pub marks: (Option<f64>, Option<f64>),
    pub section: Option<Id>,
    pub note: Option<Id>,
    pub media: Option<Id>,
    /// The frame of that media under the pointer.
    pub skimmed: Option<f64>,
}

impl On {
    /// What is selected, at the playhead.
    pub fn here(models: &Models, cx: &App) -> Self {
        let session = models.session.read(cx);
        let stage = models.stage.read(cx);
        let playhead = models.transport.read(cx).frame();
        let selected = session.selected.clone();
        let board = session.kept_board();
        let is_one = board.is_some_and(|board| board.desk().is_link_selection(&selected));
        let items = match is_one {
            true => selected[..1].to_vec(),
            false => selected.clone(),
        };
        Self {
            items,
            selected,
            reach: session.reach(stage.linking),
            playhead,
            frame: playhead,
            gap: session.gap.clone(),
            marks: (stage.mark_in, stage.mark_out),
            ..Self::default()
        }
    }

    pub fn at(self, at: Point<Pixels>) -> Self {
        Self { at, ..self }
    }

    /// With the item that was pointed at in front.
    pub fn item(mut self, id: &str) -> Self {
        match self.items.iter().position(|it| it == id) {
            Some(place) => self.items.swap(0, place),
            None if self.items.len() == 1 => self.items = vec![id.to_string()],
            None => {}
        }
        self
    }

    pub fn first(&self) -> Result<&Id, String> {
        let first = self.items.first();
        first.ok_or_else(|| "Select something first".to_string())
    }

    pub fn one(&self) -> Result<&Id, String> {
        match self.items.as_slice() {
            [] => Err("Select something first".to_string()),
            [one] => Ok(one),
            _ => Err("Select one item".to_string()),
        }
    }

    pub fn clip<'a>(&self, board: &'a Board) -> Option<&'a Clip> {
        board.clip(self.items.first()?)
    }

    pub fn track<'a>(&self, board: &'a Board) -> Option<&'a Track> {
        let id = self.track.as_ref()?;
        let mut lanes = board.lanes.iter();
        Some(&*lanes.find(|lane| lane.id() == id)?.track)
    }

    pub fn track_id(&self) -> Result<&Id, String> {
        let track = self.track.as_ref();
        track.ok_or_else(|| "That track isn't in the project any more.".to_string())
    }

    pub fn media<'a>(&self, board: &'a Board) -> Option<&'a Arc<Media>> {
        let id = match &self.media {
            Some(id) => id,
            None => self.clip(board)?.item.media.as_ref()?,
        };
        let mut media = board.project.media.iter();
        media.find(|media| media.id == *id)
    }

    pub fn section<'a>(&self, board: &'a Board) -> Option<&'a Section> {
        let id = self.section.as_ref()?;
        let mut sections = board.project.sections.iter().flatten();
        sections.find(|section| section.id == *id)
    }

    /// From In to Out. A mark that isn't set is the start or the end.
    pub fn span(&self, board: &Board) -> Option<(f64, f64)> {
        let span = board.desk().marked_span(self.marks)?;
        Some((span.from, span.to))
    }

    pub fn marked(&self, board: &Board) -> Result<(f64, f64), String> {
        match self.span(board) {
            Some((from, to)) if to > from => Ok((from, to)),
            _ => Err("Mark In and Out first".to_string()),
        }
    }

    pub fn is_in_marks(&self, board: &Board) -> bool {
        let span = self.span(board);
        span.is_some_and(|(from, to)| from <= self.frame && self.frame <= to)
    }
}
