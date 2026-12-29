//! The words of the timeline in the order they are heard, item by item.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gpui::SharedString;
use uncut_core::plan::Desk;
use uncut_core::transcript::{
    FillerKind, HeardWord, HeardWords, TranscriptScope, begins_after_fillers,
};
use uncut_model::{Id, Item, Project};

use crate::analyses::{Analyses, Spoken};

/// A word by the item it is heard in and its place in the transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    pub item: Id,
    pub index: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub block: usize,
    /// The sound it comes from, when that is another item.
    pub via: Option<Id>,
    pub index: usize,
    pub from: f64,
    pub to: f64,
    pub text: SharedString,
    pub filler: Option<FillerKind>,
    /// The seconds of quiet between it and the next one.
    pub pause: Option<f64>,
}

/// What one item of the timeline says.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub item: Id,
    pub name: SharedString,
    /// The track, when it isn't the main one.
    pub track: Option<SharedString>,
    pub start: f64,
    pub media: Id,
    pub media_name: SharedString,
    pub words: Range<usize>,
    /// An item before it plays the same media.
    pub is_repeat: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub blocks: Vec<Block>,
    pub words: Vec<Word>,
}

fn block(
    project: &Project,
    item: &Item,
    start: f64,
    media: Id,
    track: Option<&str>,
) -> Option<Block> {
    let known = project.media.iter().find(|it| it.id == media)?;
    let name = item.name.clone().unwrap_or_else(|| known.name.clone());
    Some(Block {
        item: item.id.clone(),
        name: name.into(),
        track: track.map(|name| name.to_string().into()),
        start,
        media,
        media_name: known.name.clone().into(),
        words: 0..0,
        is_repeat: false,
    })
}

/// The items that are read: the clips of the main track that can speak, or those of a scope.
fn blocks_of(desk: &Desk, scope: Option<&TranscriptScope>) -> Vec<Block> {
    let project = desk.project();
    let read = match scope {
        Some(scope) => {
            let items = scope.items.iter();
            items.map(|id| (id.clone(), scope.media.clone())).collect()
        }
        None => desk.speaking_on_main(),
    };
    let blocks = read.into_iter().filter_map(|(id, media)| {
        let spot = desk.find(&id)?;
        let track = scope.map(|_| spot.track.name.as_str());
        block(project, spot.item, spot.start, media, track)
    });
    let mut blocks: Vec<Block> = blocks.collect();
    let mut seen = HashSet::new();
    for block in &mut blocks {
        block.is_repeat = !seen.insert(block.media.clone());
    }
    blocks
}

impl Page {
    pub fn new(
        desk: &Desk,
        analyses: &Analyses,
        heard: &HeardWords,
        scope: Option<&TranscriptScope>,
    ) -> Self {
        let mut blocks = blocks_of(desk, scope);
        let said = heard.on_timeline(desk.project(), scope);
        let transcribed = analyses.transcribed();
        let heard: HashSet<_> = said.iter().map(|word| (word.media, word.index)).collect();
        let mut by_item: HashMap<&str, Vec<&HeardWord>> = HashMap::new();
        for word in &said {
            by_item.entry(word.clip).or_default().push(word);
        }
        let mut words = Vec::with_capacity(said.len());
        for (at, block) in blocks.iter_mut().enumerate() {
            let first = words.len();
            let own = by_item.remove(block.item.as_str()).unwrap_or_default();
            let speech = transcribed.get(&block.media);
            let marks = match analyses.spoken(&block.media) {
                Some(Spoken::Here(marks)) => Some(marks),
                _ => None,
            };
            for (place, word) in own.iter().enumerate() {
                let text = speech.and_then(|it| it.transcript.words.get(word.index));
                let text = text.map_or("", |word| word.text.trim());
                let gone = |place: usize| {
                    let filler = marks?.fillers.get(&place)?;
                    let is_gone =
                        *filler == FillerKind::Hesitation && !heard.contains(&(word.media, place));
                    let words = &speech?.transcript.words;
                    is_gone.then(|| words[place].text.as_str())
                };
                let capital = begins_after_fillers(text, word.index, gone);
                let next = own.get(place + 1).map(|word| word.index);
                let pause = marks.and_then(|it| it.pauses.get(&word.index).copied());
                words.push(Word {
                    block: at,
                    via: word.via.map(str::to_string),
                    index: word.index,
                    from: word.from,
                    to: word.to,
                    text: capital.unwrap_or_else(|| text.to_string()).into(),
                    filler: marks.and_then(|it| it.fillers.get(&word.index).copied()),
                    pause: pause.filter(|_| next == Some(word.index + 1)),
                });
            }
            block.words = first..words.len();
        }
        Self { blocks, words }
    }

    /// The blocks under each heading: those after one another that play the same.
    pub fn runs(&self) -> Vec<Range<usize>> {
        let is_same = |a: &Block, b: &Block| a.media == b.media && a.track == b.track;
        let mut first = 0;
        let runs = self.blocks.chunk_by(is_same).map(|run| {
            let run = first..first + run.len();
            first = run.end;
            run
        });
        runs.collect()
    }

    /// The words of blocks that follow each other.
    pub fn said_in(&self, run: &Range<usize>) -> Range<usize> {
        let (first, last) = (&self.blocks[run.start], &self.blocks[run.end - 1]);
        first.words.start..last.words.end
    }

    pub fn key(&self, place: usize) -> Option<Key> {
        let word = self.words.get(place)?;
        Some(Key {
            item: self.blocks[word.block].item.clone(),
            index: word.index,
        })
    }

    pub fn find(&self, key: &Key) -> Option<usize> {
        let block = self.blocks.iter().find(|block| block.item == key.item)?;
        let words = self.words[block.words.clone()].iter();
        let place = words.clone().position(|word| word.index == key.index)?;
        Some(block.words.start + place)
    }

    /// The words from one to another, whichever comes first.
    pub fn between(&self, (one, other): &(Key, Key)) -> Range<usize> {
        match self.find(one).zip(self.find(other)) {
            Some((one, other)) => one.min(other)..one.max(other) + 1,
            None => 0..0,
        }
    }

    /// The last word that has begun at a frame.
    fn begun_at(&self, frame: f64) -> Option<usize> {
        let begun = self.words.partition_point(|word| word.from <= frame);
        begun.checked_sub(1)
    }

    /// The word heard at a frame.
    pub fn heard_at(&self, frame: f64) -> Option<usize> {
        self.begun_at(frame)
            .filter(|place| frame < self.words[*place].to)
    }

    /// The next frame at which another word is heard, or none.
    pub fn next_change(&self, frame: f64) -> Option<f64> {
        let now = self.heard_at(frame).map(|place| self.words[place].to);
        let next = self.begun_at(frame).map_or(0, |place| place + 1);
        let next = self.words.get(next).map(|word| word.from);
        match (now, next) {
            (Some(now), Some(next)) => Some(now.min(next)),
            (now, next) => now.or(next),
        }
    }

    pub fn heard_words(&self, places: Range<usize>) -> Vec<HeardWord<'_>> {
        let words = self.words[places].iter().map(|word| {
            let block = &self.blocks[word.block];
            HeardWord {
                clip: &block.item,
                via: word.via.as_deref(),
                media: &block.media,
                index: word.index,
                from: word.from,
                to: word.to,
            }
        });
        words.collect()
    }

    pub fn text(&self, places: Range<usize>) -> String {
        let words: Vec<&str> = self.words[places].iter().map(|it| &*it.text).collect();
        words.join(" ")
    }
}
