use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexMap;
use uncut_compat::number::{round, to_fixed, to_text};
use uncut_model::timeline::{main_end, project_duration};
use uncut_model::{
    DeleteItem, Edge, Frame, Id, Item, ItemType, Media, Op, Project, SplitItem, TrimItem,
};

use super::edges::HeardSpeech;
use super::fillers::{hesitations_in, knows_fillers};
use super::pauses::{Pause, head_frames, pauses_of, tail_frames};
use super::spans::{
    Cutting, Played, Range, Span, ceil, count, fit, is_inside, kept_ranges, kept_starts,
    local_range, merged, quote, runs_of, text_of, word_ids,
};
use super::speech::Speech;
use crate::arrange::{
    clear_transition, pass_on_gaps, taken_ids, try_with_links, unique_id, without_number,
};
use crate::edit::apply_unchecked;
use crate::links::SoundParts;
use crate::plan::fields::move_to;
use crate::plan::{Desk, Plan, Planned, Spot};
use crate::source::media_of;

/// Words to cut, both ends included.
#[derive(Clone, Debug, PartialEq)]
pub struct CutWords {
    pub from: f64,
    pub to: f64,
    /// Only out of this clip. None for every clip that plays them.
    pub clip: Option<Id>,
}

/// What to cut out of the timeline by what is said.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextCutRequest {
    pub words: Vec<CutWords>,
    /// The pauses at least this many seconds long.
    pub pauses: Option<f64>,
    /// The sounds without a meaning: um, uh, yyy, eee.
    pub fillers: bool,
    /// Only these clips of the main track.
    pub clips: Option<Vec<Id>>,
    /// These items, wherever they are, instead of the clips of the main track.
    pub items: Option<Vec<Id>>,
    /// Whether a person picked the words: one that touches the words around it goes too, and no note
    /// has an id in it.
    pub by_hand: bool,
}

/// One stretch of a media that was cut, wherever it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct TextCut {
    /// Frames of the media.
    pub from: Frame,
    pub to: Frame,
    /// The first and last word. None for a pause.
    pub words: Option<(usize, usize)>,
    pub text: String,
    pub pauses: usize,
    pub fillers: usize,
    /// How many frames of the timeline it took.
    pub frames: Frame,
    pub clips: Vec<Id>,
}

/// An edit that cuts by text.
#[derive(Clone, Debug, PartialEq)]
pub struct CutText {
    pub plan: Plan,
    pub cuts: Vec<TextCut>,
    pub removed: Frame,
    /// The length of the project before and after.
    pub before: Frame,
    pub after: Frame,
    /// What was asked for and couldn't be done, and what is worth a look.
    pub notes: Vec<String>,
    /// The fillers that stay because they touch the words around them.
    pub stuck_fillers: usize,
    pub project: Arc<Project>,
}

/// A clip or sound to cut.
#[derive(Clone, Copy)]
struct Source<'a> {
    /// Plays the words.
    speaker: &'a Item,
    /// What is cut: the same item, or the clip it belongs to.
    target: Spot<'a>,
    /// So many frames later than the target the speaker starts.
    later: Frame,
    /// The id that names it in the words to cut.
    owner: &'a str,
}

impl Desk {
    /// Cuts words, pauses and fillers of a media out of every main clip that plays it, or out of the
    /// items asked for. The main track closes up, and so do the later pieces of an item on another
    /// track. Words around a cut keep a margin.
    pub fn cut_text(
        &self,
        media: &str,
        speech: &Speech,
        request: &TextCutRequest,
    ) -> Planned<CutText> {
        let media = self
            .project()
            .media
            .iter()
            .find(|other| other.id == media)
            .ok_or_else(|| format!("There's no media \"{media}\" in this project."))?;
        if request.words.is_empty() && request.pauses.is_none() && !request.fillers {
            return Err("Say what to remove: word ranges, pauses or fillers.".to_owned());
        }
        let main = self.project().main_track();
        let main = main.ok_or("This project has no main track.")?;
        if request.items.is_none() && main.locked == Some(true) {
            return Err("The main track is locked. Unlock it to cut by text.".to_owned());
        }
        TextCutting::new(self, media, speech, request)?.plan()
    }

    fn text_sources<'a>(&'a self, media: &str, request: &'a TextCutRequest) -> Vec<Source<'a>> {
        match &request.items {
            Some(items) => self.asked_sources(media, items),
            None => self.main_sources(media, request),
        }
    }

    fn main_sources<'a>(&'a self, media: &str, request: &TextCutRequest) -> Vec<Source<'a>> {
        let parts = SoundParts::new(&self.project().tracks);
        let is_asked = |clip: &Item| {
            let named = |words: &CutWords| words.clip.as_ref() == Some(&clip.id);
            let clips = request.clips.as_ref();
            clips.is_none_or(|clips| clips.contains(&clip.id)) || request.words.iter().any(named)
        };
        let clips = self.spots().filter(Spot::is_main);
        let clips =
            clips.filter(|spot| spot.item.item_type == ItemType::Clip && is_asked(spot.item));
        let plays = |item: &Item| item.media.as_deref() == Some(media);
        clips
            .flat_map(|clip| {
                let speakers = match plays(clip.item) {
                    true => vec![clip],
                    false => self.speakers_under(&clip, &parts, media),
                };
                let source = move |speaker: Spot<'a>| Source {
                    speaker: speaker.item,
                    target: clip,
                    later: speaker.start - clip.start,
                    owner: &clip.item.id,
                };
                speakers.into_iter().map(source)
            })
            .collect()
    }

    /// The parts of a recording under a clip: one that starts with it, or what was laid along it.
    fn speakers_under<'a>(
        &'a self,
        clip: &Spot,
        parts: &SoundParts<'a>,
        media: &str,
    ) -> Vec<Spot<'a>> {
        let is_linked = |part: &Spot| part.item.link.is_some() && part.item.link == clip.item.link;
        let parts = parts.of(clip.item).into_iter();
        let parts = parts.filter(|part| part.media.as_deref() == Some(media));
        let parts: Vec<_> = parts.filter_map(|part| self.find(&part.id)).collect();
        let is_along = |part: &Spot| part.start >= clip.start && part.end() <= clip.end();
        if parts.iter().all(|part| is_linked(part) && is_along(part)) {
            return parts;
        }
        let first = parts.into_iter().next();
        first
            .filter(|part| part.start == clip.start)
            .into_iter()
            .collect()
    }

    fn asked_sources<'a>(&'a self, media: &str, items: &'a [Id]) -> Vec<Source<'a>> {
        let mut sources: Vec<Source> = Vec::new();
        for id in items {
            let Some(spot) = self.find(id) else {
                continue;
            };
            let plays = matches!(spot.item.item_type, ItemType::Clip | ItemType::Audio)
                && spot.item.media.as_deref() == Some(media)
                && spot.item.reverse != Some(true);
            if !plays {
                continue;
            }
            let clip = Some(spot).filter(|spot| spot.item.item_type == ItemType::Audio);
            let clip = clip.and_then(|sound| self.clip_over(&sound));
            let target = clip.unwrap_or(spot);
            if sources
                .iter()
                .all(|source| source.target.item.id != target.item.id)
            {
                sources.push(Source {
                    speaker: spot.item,
                    target,
                    later: 0.0,
                    owner: &spot.item.id,
                });
            }
        }
        sources
    }

    /// The clip a sound is linked to that plays the same frames. The sound follows its cuts.
    fn clip_over<'a>(&'a self, sound: &Spot) -> Option<Spot<'a>> {
        let speed = |item: &Item| item.speed.unwrap_or(1.0);
        self.mates(&sound.item.id).find(|mate| {
            mate.item.item_type == ItemType::Clip
                && mate.start == sound.start
                && mate.item.duration == sound.item.duration
                && speed(mate.item) == speed(sound.item)
        })
    }
}

/// The words asked for.
#[derive(Default)]
struct Asked {
    everywhere: BTreeSet<usize>,
    in_clip: IndexMap<Id, BTreeSet<usize>>,
    fillers: BTreeSet<usize>,
}

impl Asked {
    fn new(words: &[CutWords], count_of_words: usize) -> Planned<Self> {
        let mut asked = Self::default();
        for range in words {
            let is_whole = range.from.fract() == 0.0 && range.to.fract() == 0.0;
            if !is_whole || range.from < 0.0 || range.to < range.from {
                let (from, to) = (to_text(range.from), to_text(range.to));
                return Err(format!(
                    "A word range must go from a word to the same or a later one (got {from}–{to})."
                ));
            }
            if range.to >= count_of_words as f64 {
                return Err(format!(
                    "The transcript has {} (w0–w{}); there's no w{}.",
                    count(count_of_words, "word"),
                    count_of_words as f64 - 1.0,
                    to_text(range.to),
                ));
            }
            let into = match &range.clip {
                Some(clip) => asked.in_clip.entry(clip.clone()).or_default(),
                None => &mut asked.everywhere,
            };
            into.extend(range.from as usize..=range.to as usize);
        }
        Ok(asked)
    }

    fn of(&self, owner: &str) -> BTreeSet<usize> {
        let own = self.in_clip.get(owner).into_iter().flatten();
        self.everywhere.iter().chain(own).copied().collect()
    }

    fn all(&self) -> BTreeSet<usize> {
        let own = self.in_clip.values().flatten();
        self.everywhere.iter().chain(own).copied().collect()
    }
}

/// The same words, or the same pause, cut out of one or more clips.
#[derive(Default)]
struct Entry {
    from: Frame,
    to: Frame,
    words: BTreeSet<usize>,
    pauses: usize,
    fillers: usize,
    frames: Frame,
    clips: Vec<Id>,
}

#[derive(PartialEq, Eq, Hash)]
enum EntryKey {
    Words(Vec<usize>),
    Pause(u64, u64),
}

impl EntryKey {
    fn of(span: &Span) -> Self {
        if span.words.is_empty() {
            Self::Pause(span.from.to_bits(), span.to.to_bits())
        } else {
            let words: BTreeSet<_> = span.words.iter().copied().collect();
            Self::Words(words.into_iter().collect())
        }
    }
}

struct TextCutting<'a> {
    desk: &'a Desk,
    media: &'a Media,
    speech: &'a Speech,
    request: &'a TextCutRequest,
    heard: HeardSpeech,
    /// The frames of the media.
    length: Frame,
    asked: Asked,
    pauses: Vec<Pause>,
    /// Where each item's words are cut out of, without those that are locked.
    sources: Vec<Source<'a>>,
    /// The items that say the words, with the locked ones.
    speakers: HashSet<&'a str>,
    has_locked: bool,
    /// What is cut out of each item, in its own frames.
    ranges: HashMap<&'a str, Vec<Range>>,
    entries: IndexMap<EntryKey, Entry>,
    cut_words: BTreeSet<usize>,
    /// Words that can't be cut without the ones around them, or that last less than a frame.
    tight: HashSet<usize>,
    slow: HashSet<usize>,
    notes: Vec<String>,
}

/// The ops of a cut, and what was made on the way.
#[derive(Default)]
struct Ops<'a> {
    ops: Vec<Op>,
    moves: Vec<Op>,
    /// The main clips that lose the transition into them.
    dropped: Vec<&'a str>,
    taken: HashSet<Id>,
    pieces: Vec<Id>,
    /// The item whose linked sound says the words after its own end.
    too_short: Option<&'a str>,
}

impl<'a> TextCutting<'a> {
    fn new(
        desk: &'a Desk,
        media: &'a Media,
        speech: &'a Speech,
        request: &'a TextCutRequest,
    ) -> Planned<Self> {
        let heard = speech.heard();
        let fps = desk.project().canvas.fps;
        let transcript = &speech.transcript;
        let probed = media.probe.as_ref().and_then(|probe| probe.frames);
        let last_end = heard.words.last().map_or(0.0, |word| word.end);
        let seconds = transcript.seconds.unwrap_or(last_end);
        let mut cutting = Self {
            length: probed.unwrap_or_else(|| ceil(seconds * fps)),
            asked: Asked::new(&request.words, heard.words.len())?,
            pauses: Vec::new(),
            sources: Vec::new(),
            speakers: HashSet::new(),
            has_locked: false,
            ranges: HashMap::new(),
            entries: IndexMap::new(),
            cut_words: BTreeSet::new(),
            tight: HashSet::new(),
            slow: HashSet::new(),
            notes: Vec::new(),
            desk,
            media,
            speech,
            request,
            heard,
        };
        cutting.find_fillers();
        cutting.find_pauses()?;
        cutting.find_sources();
        Ok(cutting)
    }

    fn fps(&self) -> f64 {
        self.desk.project().canvas.fps
    }

    /// How a note names an item.
    fn called(&self, id: &str) -> String {
        let spot = self.desk.find(id).filter(|_| self.request.by_hand);
        let own = spot.and_then(|spot| spot.item.name.clone());
        let file = || {
            let media = media_of(self.desk.project(), spot?.item)?;
            Some(media.name.clone())
        };
        own.or_else(file).unwrap_or_else(|| id.to_owned())
    }

    fn find_fillers(&mut self) {
        if !self.request.fillers {
            return;
        }
        let language = self.speech.transcript.language.as_deref();
        if !knows_fillers(language) {
            let language = language.unwrap_or("in an unknown language");
            self.notes.push(format!(
                "Fillers are only recognised in English and Polish (this transcript is {language})."
            ));
        }
        self.asked.fillers = hesitations_in(&self.speech.transcript)
            .into_iter()
            .collect();
        self.asked.everywhere.extend(&self.asked.fillers);
    }

    fn find_pauses(&mut self) -> Planned<()> {
        let Some(least) = self.request.pauses else {
            return Ok(());
        };
        if !(least.is_finite() && least > 0.0) {
            return Err("pauses.min must be a number of seconds above 0.".to_owned());
        }
        let mut sounds = self.speech.sounds();
        sounds.segments = &[];
        self.pauses = pauses_of(&self.heard.words, &sounds, least.max(0.05));
        Ok(())
    }

    fn find_sources(&mut self) {
        let sources = self.desk.text_sources(&self.media.id, self.request);
        let speakers = sources.iter().map(|source| source.speaker.id.as_str());
        self.speakers = speakers.collect();
        let (locked, open): (Vec<_>, Vec<_>) = sources.into_iter().partition(|source| {
            let target = &source.target;
            target.item.locked == Some(true) || target.track.locked == Some(true)
        });
        self.sources = open;
        self.has_locked = !locked.is_empty();
        if self.has_locked {
            let ids: Vec<_> = locked
                .iter()
                .map(|source| self.called(&source.target.item.id))
                .collect();
            let (are, them) = if locked.len() == 1 {
                ("is", "it")
            } else {
                ("are", "them")
            };
            let ids = ids.join(", ");
            self.notes.push(format!(
                "{ids} {are} locked, so nothing was cut from {them}."
            ));
        }
    }

    fn plan(mut self) -> Planned<CutText> {
        for source in self.sources.clone() {
            self.measure(&source);
        }
        let removed = self.removed_ranges();
        let cut: HashSet<&str> = self
            .sources
            .iter()
            .map(|source| source.target.item.id.as_str())
            .filter(|id| self.ranges.contains_key(id))
            .collect();
        let followers = self.followers(&removed, &cut);
        let ops = self.ops(&removed, &followers);
        self.note_what_stayed();
        self.note_other_uses(&cut);
        let (ops, project) = self.checked(ops)?;
        let shorter = main_end(self.desk.project()) - main_end(&project);
        if shorter > 0.0 {
            self.note_what_stands_still(&cut, &followers);
        }
        let length = |ranges: &[Range]| ranges.iter().map(|(from, to)| to - from).sum();
        let removed = if shorter > 0.0 {
            shorter
        } else {
            length(&removed)
        };
        Ok(self.finish(ops, project, removed))
    }

    /// Finds what to cut out of one clip.
    fn measure(&mut self, source: &Source<'a>) {
        let speaker = source.speaker;
        let removed = self.asked.of(source.owner);
        if removed.is_empty() && self.pauses.is_empty() {
            return;
        }
        let played = Played::by(speaker, self.fps());
        let cutting = Cutting {
            heard: &self.heard,
            removed: &removed,
            fillers: &self.asked.fillers,
            pauses: &self.pauses,
            fps: self.fps(),
            length: self.length,
            played,
            by_hand: self.request.by_hand,
        };
        let found = cutting.spans();
        self.tight.extend(found.tight);
        let mut ranges = Vec::new();
        for span in found.spans {
            let (from, to) = local_range(speaker, span.from, span.to);
            if to > from {
                ranges.push(((from + source.later).max(0.0), to + source.later));
                self.count(source, span, (from, to));
            } else if speaker.speed.unwrap_or(1.0) != 1.0 || speaker.speed_curve().is_some() {
                let words = span.words.iter().copied();
                let words = words.filter(|index| played.plays(&self.heard.words[*index]));
                self.slow.extend(words);
            }
        }
        ranges.retain(|(from, to)| to > from);
        let target = source.target.item.id.as_str();
        ranges.extend(self.ranges.remove(target).into_iter().flatten());
        if !ranges.is_empty() {
            self.ranges.insert(target, merged(ranges));
        }
    }

    fn count(&mut self, source: &Source, span: Span, (from, to): Range) {
        let speaker = source.speaker;
        self.cut_words.extend(&span.words);
        let first = speaker.in_frame.unwrap_or(0.0);
        let media_frame = |frame: Frame| round(first + speaker.source_frames(frame));
        let (media_from, media_to) = (media_frame(from), media_frame(to));
        let key = EntryKey::of(&span);
        let entry = self.entries.entry(key).or_insert_with(|| Entry {
            from: media_from,
            to: media_to,
            pauses: span.pauses,
            fillers: span.fillers,
            ..Entry::default()
        });
        entry.from = entry.from.min(media_from);
        entry.to = entry.to.max(media_to);
        entry.words.extend(span.words);
        entry.frames += to - from;
        let target = &source.target.item.id;
        if entry.clips.last() != Some(target) {
            entry.clips.push(target.clone());
        }
    }

    /// The stretches of the timeline that go.
    fn removed_ranges(&self) -> Vec<Range> {
        let ranges = self.sources.iter().flat_map(|source| {
            let start = source.target.start;
            let ranges = self.ranges.get(source.target.item.id.as_str());
            let ranges = ranges.into_iter().flatten();
            ranges.map(move |(from, to)| (start + from, start + to))
        });
        merged(ranges.collect())
    }

    /// The other parts of the groups of what is cut, which get the same cuts.
    fn followers(&mut self, removed: &[Range], cut: &HashSet<&str>) -> Vec<Spot<'a>> {
        let mut followers: Vec<Spot> = Vec::new();
        let mut done = HashSet::new();
        for source in self.sources.clone() {
            let target = source.target.item;
            let group = target.group.as_deref().filter(|group| !group.is_empty());
            let Some(group) = group.filter(|_| cut.contains(target.id.as_str())) else {
                continue;
            };
            if !done.insert(group) {
                continue;
            }
            for spot in self.desk.spots().filter(|spot| !spot.is_main()) {
                if spot.item.group.as_deref() != Some(group) || !self.may_follow(&spot, cut) {
                    continue;
                }
                let own = removed.iter().map(|(from, to)| {
                    let (from, to) = (from.max(spot.start), to.min(spot.end()));
                    (from - spot.start, to - spot.start)
                });
                let own: Vec<_> = own.filter(|(from, to)| to > from).collect();
                if !own.is_empty() {
                    self.ranges.insert(&spot.item.id, own);
                    followers.push(spot);
                }
            }
        }
        followers
    }

    fn may_follow(&self, spot: &Spot, cut: &HashSet<&str>) -> bool {
        let is_locked = spot.item.locked == Some(true) || spot.track.locked == Some(true);
        matches!(spot.item.item_type, ItemType::Clip | ItemType::Audio)
            && !is_locked
            && !cut.contains(spot.item.id.as_str())
            && !self.is_linked_to(&spot.item.id, cut)
    }

    fn is_linked_to(&self, item: &str, others: &HashSet<&str>) -> bool {
        let mut mates = self.desk.mates(item);
        mates.any(|mate| others.contains(mate.item.id.as_str()))
    }

    fn ops(&self, removed: &[Range], followers: &[Spot<'a>]) -> Ops<'a> {
        let mut made = Ops {
            taken: taken_ids(self.desk.project()),
            ..Ops::default()
        };
        let targets = self.sources.iter().map(|source| source.target);
        let mut done = HashSet::new();
        for target in targets.chain(followers.iter().copied()) {
            if done.insert(target.item.id.as_str())
                && let Some(ranges) = self.ranges.get(target.item.id.as_str())
            {
                made.cut_item(&target, ranges, removed);
            }
        }
        made.close_up(self.desk.project());
        made
    }

    /// The ops with those that fit the pieces, and the project after them.
    fn checked(&self, made: Ops) -> Planned<(Vec<Op>, Arc<Project>)> {
        let project = self.desk.project();
        let cant = |why: String| format!("That cut doesn't work: {why}.");
        if let Some(item) = made.too_short {
            let item = self.called(item);
            return Err(cant(format!(
                "the sound linked to {item} says those words after it ends"
            )));
        }
        let mut ops = made.ops;
        let draft =
            apply_unchecked(project, &ops).map_err(|error| cant(error.into_first_message()))?;
        let items = draft.tracks.iter().flat_map(|track| &track.items);
        let items: HashMap<_, _> = items.map(|item| (item.id.as_str(), item)).collect();
        let pieces = made.pieces.iter().filter_map(|id| items.get(id.as_str()));
        ops.extend(pieces.filter_map(|piece| fit(piece, project.canvas.fps)));
        let after = try_with_links(project, &ops)?.map_err(cant)?;
        Ok((ops, after))
    }

    /// Says why words that were asked for are still there.
    fn note_what_stayed(&mut self) {
        let asked = self.asked.all();
        let stayed: BTreeSet<_> = asked.difference(&self.cut_words).copied().collect();
        for run in runs_of(&stayed) {
            let text = quote(&text_of(&self.heard.words, &run), 48);
            let named = match self.request.by_hand {
                true => text,
                false => format!("{text} ({})", word_ids(run[0], run[run.len() - 1])),
            };
            let note = if !run.iter().any(|index| self.is_heard(*index)) {
                let gone = if self.has_locked {
                    " (or only in a locked clip)"
                } else {
                    " any more (already cut)"
                };
                format!("{named} isn't in the edit{gone}, so nothing changed there.")
            } else if run.iter().any(|index| self.slow.contains(index)) {
                format!(
                    "{named} is too short to cut at the clip's speed: it lasts less than a frame there."
                )
            } else if run.iter().any(|index| self.tight.contains(index)) {
                format!(
                    "{named} runs into the words around it, so it can't be cut without clipping them."
                )
            } else {
                continue;
            };
            self.notes.push(note);
        }
        self.note_pauses_that_stayed();
        if self.speakers.is_empty() {
            let media = &self.media.name;
            self.notes.push(if self.request.items.is_some() {
                format!("None of those items plays {media}.")
            } else {
                let among = match self.request.clips {
                    Some(_) => " (among the clips asked for)",
                    None => "",
                };
                format!("No clip on the main track uses {media}{among}.")
            });
        }
    }

    /// Whether a clip that should lose the word plays it.
    fn is_heard(&self, index: usize) -> bool {
        self.sources.iter().any(|source| {
            let is_asked = self.asked.everywhere.contains(&index) || {
                let own = self.asked.in_clip.get(source.owner);
                own.is_some_and(|own| own.contains(&index))
            };
            is_asked && Played::by(source.speaker, self.fps()).plays(&self.heard.words[index])
        })
    }

    fn note_pauses_that_stayed(&mut self) {
        let was_cut = self.entries.values().any(|entry| entry.pauses > 0);
        if self.request.pauses.is_none() || was_cut {
            return;
        }
        self.notes.push(if self.pauses.is_empty() || self.sources.is_empty() {
            "There are no pauses that long in the edit.".to_owned()
        } else {
            let pauses = count(self.pauses.len(), "pause");
            let are_not = if self.pauses.len() == 1 {
                "isn't"
            } else {
                "aren't"
            };
            let (tail, head) = (tail_frames(self.fps()), head_frames(self.fps()));
            format!(
                "The {pauses} of that length {are_not} in the edit, or leave nothing to cut after \
                 keeping {tail} frames after the words and {head} before them."
            )
        });
    }

    fn note_other_uses(&mut self, cut: &HashSet<&str>) {
        if self.request.items.is_some() || self.ranges.is_empty() {
            return;
        }
        let others = self.desk.spots().filter(|spot| {
            !spot.is_main()
                && spot.item.media.as_ref() == Some(&self.media.id)
                && !self.speakers.contains(spot.item.id.as_str())
                && !self.is_linked_to(&spot.item.id, cut)
        });
        let others: Vec<_> = others.map(|spot| spot.item.id.as_str()).collect();
        if others.is_empty() {
            return;
        }
        let (use_, them) = if others.len() == 1 {
            ("uses", "it")
        } else {
            ("use", "them")
        };
        let (others, media) = (others.join(", "), &self.media.name);
        self.notes.push(format!(
            "{others} on other tracks also {use_} {media} and weren't cut: cut {them} by item."
        ));
    }

    /// Names what is on the other tracks after the first cut: the main track moved under it.
    fn note_what_stands_still(&mut self, cut: &HashSet<&str>, followers: &[Spot]) {
        let targets = self.sources.iter().map(|source| source.target);
        let first_cut = targets
            .filter(Spot::is_main)
            .filter_map(|target| {
                let ranges = self.ranges.get(target.item.id.as_str())?;
                Some(target.start + ranges[0].0)
            })
            .fold(f64::INFINITY, f64::min);
        let followed = followers.iter().map(|spot| spot.item.id.as_str());
        let moved: HashSet<_> = cut.iter().copied().chain(followed).collect();
        let still = self.desk.spots().filter(|spot| {
            let end = spot.item.start.unwrap_or(0.0) + spot.item.duration;
            !spot.is_main()
                && end > first_cut
                && !moved.contains(spot.item.id.as_str())
                && !self.is_linked_to(&spot.item.id, &moved)
        });
        let still: Vec<_> = still.map(|spot| spot.item.id.as_str()).collect();
        if still.is_empty() {
            return;
        }
        let more = if still.len() > 4 { ", …" } else { "" };
        let named = still[..still.len().min(4)].join(", ");
        self.notes.push(format!(
            "Items on other tracks ({named}{more}) didn't move with the main track; check they \
             still line up."
        ));
    }

    fn finish(mut self, ops: Vec<Op>, project: Arc<Project>, removed: Frame) -> CutText {
        let mut entries: Vec<_> = std::mem::take(&mut self.entries).into_values().collect();
        entries.sort_by(|a, b| a.from.total_cmp(&b.from));
        let cuts: Vec<_> = entries
            .into_iter()
            .map(|entry| self.cut_of(entry))
            .collect();
        let summary = if ops.is_empty() {
            String::new()
        } else {
            self.summary(&cuts, removed)
        };
        if ops.is_empty() && self.notes.is_empty() {
            let only_fillers = self.request.words.is_empty() && self.request.pauses.is_none();
            let note = if only_fillers {
                "There are no hesitation fillers in the edit."
            } else {
                "Nothing to cut."
            };
            self.notes.push(note.to_owned());
        }
        let fillers = self.asked.fillers.iter();
        let stuck = fillers.filter(|it| self.tight.contains(it) && self.is_heard(**it));
        let stuck_fillers = stuck.count();
        CutText {
            stuck_fillers,
            plan: Plan::new(ops, summary),
            cuts,
            removed,
            before: project_duration(&self.desk.project().tracks),
            after: project_duration(&project.tracks),
            notes: self.notes,
            project,
        }
    }

    fn cut_of(&self, entry: Entry) -> TextCut {
        let words: Vec<_> = entry.words.into_iter().collect();
        TextCut {
            from: entry.from,
            to: entry.to,
            words: words.first().copied().zip(words.last().copied()),
            text: text_of(&self.heard.words, &words),
            pauses: entry.pauses,
            fillers: entry.fillers,
            frames: entry.frames,
            clips: entry.clips,
        }
    }

    fn summary(&self, cuts: &[TextCut], removed: Frame) -> String {
        let seconds = format!("{} s", to_fixed(removed / self.fps(), 1));
        let pauses = cuts.iter().map(|cut| cut.pauses).sum();
        let ranges = cuts.iter().filter_map(|cut| cut.words);
        let words: HashSet<_> = ranges.flat_map(|(first, last)| first..=last).collect();
        if self.request.words.is_empty() && !self.request.fillers {
            return format!("Removed {} ({seconds})", count(pauses, "pause"));
        }
        if self.request.words.is_empty() && self.request.pauses.is_none() {
            let fillers = cuts.iter().map(|cut| cut.fillers).sum();
            return format!("Removed {} ({seconds})", count(fillers, "filler"));
        }
        if let [cut] = cuts
            && pauses == 0
            && !cut.text.is_empty()
        {
            return format!("Cut {} ({seconds})", quote(&cut.text, 40));
        }
        let counted = [(words.len(), "word"), (pauses, "pause")];
        let counted = counted.into_iter().filter(|(number, _)| *number > 0);
        let counted: Vec<_> = counted.map(|(number, one)| count(number, one)).collect();
        format!("Cut {} ({seconds})", counted.join(" and "))
    }
}

impl<'a> Ops<'a> {
    fn cut_item(&mut self, target: &Spot<'a>, ranges: &[Range], removed: &[Range]) {
        let item: &'a Item = target.item;
        let kept = kept_ranges(item, ranges);
        if target.is_main() {
            self.drop_transitions(target, &kept);
        }
        // Later cuts first: what is left of an item before a cut keeps its id and its frames.
        let base = without_number(&item.id);
        let inside = ranges.iter().filter(|range| is_inside(item, **range));
        let new_ids: Vec<_> = inside.map(|_| unique_id(base, &mut self.taken)).collect();
        let mut unused = new_ids.clone();
        let mut end = item.duration;
        for (from, to) in ranges.iter().rev().copied() {
            let shorten = |edge, frames| Op::from(TrimItem::new(item.id.clone(), edge, frames));
            if to >= end && from == 0.0 {
                self.ops.push(DeleteItem::new(item.id.clone()).into());
            } else if to >= end {
                self.ops.push(shorten(Edge::End, end - from));
            } else if from == 0.0 {
                self.ops.push(shorten(Edge::Start, to));
            } else if let Some(piece) = unused.pop() {
                let split = SplitItem::new(item.id.clone(), to, piece.clone());
                self.ops.push(split.into());
                self.ops.push(shorten(Edge::End, to - from));
                self.pieces.push(piece);
            } else {
                self.too_short = Some(&item.id);
            }
            end = from;
        }
        if !kept.is_empty() {
            self.pieces.push(item.id.clone());
        }
        if !target.is_main() {
            self.close_pieces(target, ranges, &new_ids, removed);
        }
    }

    /// A transition needs a part that is twice as long next to it.
    fn drop_transitions(&mut self, target: &Spot<'a>, kept: &[Range]) {
        let item = target.item;
        let has_room = |part: Option<&Range>, is_at_edge: fn(&Range, Frame) -> bool, needed| {
            part.is_some_and(|part| {
                is_at_edge(part, item.duration) && part.1 - part.0 >= 2.0 * needed
            })
        };
        if let Some(transition) = &item.transition_in
            && !has_room(kept.first(), |part, _| part.0 == 0.0, transition.duration)
        {
            self.drop_into(&item.id);
        }
        let next = target.track.items.get(target.index + 1);
        if let Some(next) = next
            && let Some(transition) = &next.transition_in
            && !has_room(kept.last(), |part, end| part.1 == end, transition.duration)
        {
            self.drop_into(&next.id);
        }
    }

    fn drop_into(&mut self, item: &'a str) {
        if !self.dropped.contains(&item) {
            self.dropped.push(item);
        }
    }

    /// Off the main track, each part that stays moves by what went before it.
    fn close_pieces(&mut self, target: &Spot, ranges: &[Range], new_ids: &[Id], removed: &[Range]) {
        for (id, from) in kept_starts(target.item, ranges, new_ids) {
            let start = target.start + from;
            let before = removed.iter().filter(|(_, to)| *to <= start);
            let shift: Frame = before.map(|(from, to)| to - from).sum();
            if shift != 0.0 {
                self.moves.push(move_to(id, None, (start - shift).max(0.0)));
            }
        }
    }

    /// Puts everything in order: transitions go while their clips are there, and the space before a
    /// main clip that is gone stays.
    fn close_up(&mut self, project: &'a Project) {
        let Some(main) = project.main_track() else {
            return;
        };
        let deleted: HashSet<&str> = self
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::DeleteItem(op) => Some(op.item.as_str()),
                _ => None,
            })
            .collect();
        let gaps = pass_on_gaps(main, &deleted);
        for op in &gaps {
            let Op::UpdateItem(op) = op else {
                continue;
            };
            let item = main.items.iter().find(|item| item.id == op.item);
            if let Some(item) = item.filter(|item| item.transition_in.is_some()) {
                self.drop_into(&item.id);
            }
        }
        let mut ops: Vec<_> = self.dropped.iter().map(|id| clear_transition(id)).collect();
        ops.append(&mut self.ops);
        ops.extend(gaps);
        ops.append(&mut self.moves);
        self.ops = ops;
    }
}
