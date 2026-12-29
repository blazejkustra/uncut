//! The elements of the project's graphics: read from their scripts once, the one that is chosen,
//! and the graphics that show theirs on the timeline.

mod boxes;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use gpui::{AppContext as _, Context, Entity};
use uncut_core::edit::graphic_frame;
use uncut_model::{Id, Item, ItemType, JsonField as _, Project};
use uncut_script::{FoundElements, GraphicElement, element_blocks};

use self::boxes::Boxes;
use crate::host::Artwork;
use crate::session::{Pick, Session};
use crate::stage::Stage;
use crate::timeline::board::Board;
use crate::timeline::geometry::elements_height;

#[derive(Clone, Debug, PartialEq)]
pub enum Known {
    Reading,
    Here(Arc<FoundElements>),
    Failed(String),
}

struct Read {
    known: Known,
    /// The graphic's own frames that were looked at.
    length: f64,
}

pub struct Elements {
    artwork: Arc<dyn Artwork>,
    session: Entity<Session>,
    stage: Entity<Stage>,
    reads: HashMap<String, Read>,
    /// One at a time: each holds a worker for as long as the script takes.
    queue: VecDeque<(String, Arc<Project>, Arc<Item>)>,
    is_reading: bool,
    chosen: Option<(Id, String)>,
    folded: HashSet<Id>,
    boxes: Boxes,
}

/// A graphic of a script. What it shows depends on these alone.
fn key_of(project: &Project, item: &Item) -> Option<String> {
    let src = item.src.as_ref();
    let src = src.filter(|_| item.item_type == ItemType::Graphic)?;
    let canvas = project.canvas.to_value();
    let props = item.props.as_ref().map(serde_json::to_string);
    let props = props.and_then(Result::ok).unwrap_or_default();
    Some(format!("{src}\n{canvas}\n{props}"))
}

fn length_of(item: &Item) -> f64 {
    graphic_frame(item, item.duration - 1.0) + 1.0
}

impl Elements {
    pub fn new(
        artwork: Arc<dyn Artwork>,
        session: Entity<Session>,
        stage: Entity<Stage>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&session, |this, _, cx| this.look(cx)).detach();
        Self {
            artwork,
            session,
            stage,
            reads: HashMap::new(),
            queue: VecDeque::new(),
            is_reading: false,
            chosen: None,
            folded: HashSet::new(),
            boxes: Boxes::default(),
        }
    }

    /// Forgets what belonged to the project before.
    pub fn switch(&mut self, cx: &mut Context<Self>) {
        self.reads.clear();
        self.queue.clear();
        self.chosen = None;
        self.folded.clear();
        self.look(cx);
    }

    #[cfg(feature = "driver")]
    pub fn is_reading(&self) -> bool {
        self.is_reading || self.boxes.is_measuring()
    }

    /// None for what is no graphic.
    pub fn of(&self, project: &Project, item: &Item) -> Option<&Known> {
        Some(&self.reads.get(&key_of(project, item)?)?.known)
    }

    pub fn found(&self, project: &Project, item: &Item) -> Option<&Arc<FoundElements>> {
        match self.of(project, item)? {
            Known::Here(found) if !found.elements.is_empty() => Some(found),
            _ => None,
        }
    }

    /// What a graphic is drawn with, its script's own values included.
    pub fn props(&self, project: &Project, item: &Item) -> Option<&uncut_model::Object> {
        match self.of(project, item)? {
            Known::Here(found) => Some(&found.props),
            _ => None,
        }
    }

    pub fn is_folded(&self, item: &str) -> bool {
        self.folded.contains(item)
    }

    pub fn fold(&mut self, item: &Id, cx: &mut Context<Self>) {
        if !self.folded.remove(item) {
            self.folded.insert(item.clone());
        }
        self.look(cx);
        cx.notify();
    }

    /// The chosen element of an item, while the item alone is selected.
    pub fn chosen(&self, item: &str, session: &Session) -> Option<&str> {
        let is_alone = matches!(session.selected.as_slice(), [only] if only == item);
        let (of, key) = self.chosen.as_ref().filter(|_| is_alone)?;
        (of == item).then_some(key.as_str())
    }

    /// The chosen element with the graphic it belongs to.
    pub fn picked(&self, session: &Session) -> Option<(Id, Arc<FoundElements>, String)> {
        let (item, _) = self.chosen.as_ref()?;
        let key = self.chosen(item, session)?.to_string();
        let board = session.kept_board()?;
        let clip = board.clip(item)?;
        let found = self.found(&board.project, &clip.item)?;
        element_of(found, &key)?;
        Some((item.clone(), found.clone(), key))
    }

    pub fn choose(&mut self, item: &Id, key: Option<&str>, cx: &mut Context<Self>) {
        self.chosen = key.map(|key| (item.clone(), key.to_string()));
        self.session.update(cx, |session, cx| {
            session.select(item, Pick::Only, false, cx);
            cx.notify();
        });
        cx.notify();
    }

    /// Reads what isn't known yet and gives the rows their room under the lanes.
    fn look(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let Some(board) = session.kept_board() else {
            return;
        };
        let is_dragged = session.is_drafting();
        for (_, clip) in board.clips() {
            let Some(key) = key_of(&board.project, &clip.item) else {
                continue;
            };
            let length = length_of(&clip.item);
            let read = self.reads.get(&key);
            if read.is_some_and(|read| read.length >= length || is_dragged) {
                continue;
            }
            let known = read.map_or(Known::Reading, |read| read.known.clone());
            self.reads.insert(key.clone(), Read { known, length });
            let ask = (key, board.project.clone(), clip.item.clone());
            self.queue.push_back(ask);
        }
        self.make_room(&board, cx);
        self.read_next(cx);
    }

    fn make_room(&self, board: &Board, cx: &mut Context<Self>) {
        let rows_of = |item: &Item| {
            let found = self.found(&board.project, item);
            let found = found.filter(|_| !self.is_folded(&item.id));
            let blocks = found.map(|found| element_blocks(item, &found.elements));
            let rows = blocks.into_iter().flatten().map(|block| block.row + 1);
            rows.max().unwrap_or(0)
        };
        let rooms = board.lanes.iter().filter_map(|lane| {
            let rows = lane.clips.iter().map(|clip| rows_of(&clip.item)).max()?;
            (rows > 0).then(|| (lane.track.id.clone(), elements_height(rows)))
        });
        let rooms = rooms.collect();
        self.stage
            .update(cx, |stage, cx| stage.set_element_rooms(rooms, cx));
    }

    fn read_next(&mut self, cx: &mut Context<Self>) {
        if self.is_reading {
            return;
        }
        let Some((key, project, item)) = self.queue.pop_front() else {
            return;
        };
        self.is_reading = true;
        let artwork = self.artwork.clone();
        let found = cx.background_spawn(async move { artwork.elements(&project, &item) });
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                this.is_reading = false;
                if let Some(read) = this.reads.get_mut(&key) {
                    read.known = found.map_or_else(Known::Failed, |it| Known::Here(it.into()));
                }
                this.look(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

pub fn element_of<'a>(found: &'a FoundElements, key: &str) -> Option<&'a GraphicElement> {
    found.elements.iter().find(|element| element.key == key)
}
