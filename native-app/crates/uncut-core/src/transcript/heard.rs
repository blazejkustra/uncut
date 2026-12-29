use std::collections::{HashMap, HashSet};

use uncut_model::timeline::{gap_of, resolve_starts};
use uncut_model::{CaptionWord, Frame, Item, ItemType, Project};

use crate::links::SoundParts;

/// Keeps a word that starts or ends exactly on a frame from taking one more.
const FRAME_SLACK: f64 = 1e-6;

/// The words of each media, by its id.
pub type Transcripts<'a> = HashMap<&'a str, &'a [CaptionWord]>;

/// A word on the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct HeardWord<'a> {
    /// The clip it's heard in.
    pub clip: &'a str,
    /// The sound it comes from, when that is another item: a microphone under its clip.
    pub via: Option<&'a str>,
    pub media: &'a str,
    /// Its place in its media's transcript.
    pub index: usize,
    pub from: Frame,
    pub to: Frame,
}

/// Every word heard on the main track, clip by clip. A word belongs to the clip that plays its
/// middle.
pub fn words_on_main<'a>(
    project: &'a Project,
    transcripts: &Transcripts<'a>,
) -> Vec<HeardWord<'a>> {
    let Some(main) = project.main_track() else {
        return Vec::new();
    };
    let sources = Sources::new(transcripts, project.canvas.fps);
    let parts = SoundParts::new(&project.tracks);
    let starts = resolve_starts(&project.tracks);
    let mut heard = Vec::new();
    let mut start = 0.0;
    for item in &main.items {
        start += gap_of(item);
        if item.item_type == ItemType::Clip {
            let has_words = |part: &Item| {
                let media = part.media.as_deref();
                media.is_some_and(|media| transcripts.contains_key(media))
            };
            match parts.speaker(item, has_words) {
                Some(speaker) => {
                    for part in parts.of(item) {
                        if part.media == speaker.media && part.mute == speaker.mute {
                            let part_start = starts.get(part.id.as_str()).copied();
                            sources.play(part, part_start.unwrap_or(start), &item.id, &mut heard);
                        }
                    }
                }
                None => sources.play(item, start, &item.id, &mut heard),
            }
        }
        start += item.duration;
    }
    heard
}

/// Every word heard in these items, wherever they are, in timeline order. A word that two of them
/// play at the same moment is heard once.
pub fn words_in<'a>(
    project: &'a Project,
    transcripts: &Transcripts<'a>,
    items: &HashSet<&str>,
) -> Vec<HeardWord<'a>> {
    let sources = Sources::new(transcripts, project.canvas.fps);
    let starts = resolve_starts(&project.tracks);
    let start_of = |item: &Item| starts.get(item.id.as_str()).copied().unwrap_or(0.0);
    let all = project.tracks.iter().flat_map(|track| &track.items);
    let mut playing: Vec<&Item> = all
        .map(|item| &**item)
        .filter(|item| items.contains(item.id.as_str()))
        .filter(|item| matches!(item.item_type, ItemType::Clip | ItemType::Audio))
        .collect();
    playing.sort_by(|a, b| start_of(a).total_cmp(&start_of(b)));
    let mut heard = Vec::new();
    for item in playing {
        sources.play(item, start_of(item), &item.id, &mut heard);
    }
    heard.sort_by(|a, b| a.from.total_cmp(&b.from).then(a.to.total_cmp(&b.to)));
    without_doubles(heard)
}

fn without_doubles(heard: Vec<HeardWord>) -> Vec<HeardWord> {
    let mut last_ends: HashMap<(&str, usize), Vec<(Frame, Frame)>> = HashMap::new();
    let mut kept = Vec::new();
    for word in heard {
        let same_word = last_ends.entry((word.media, word.index)).or_default();
        let is_double = same_word
            .iter()
            .any(|(from, to)| *from < word.to && word.from < *to);
        if !is_double {
            same_word.push((word.from, word.to));
            kept.push(word);
        }
    }
    kept
}

/// The transcripts, ready to be searched by time.
struct Sources<'a> {
    fps: f64,
    words: HashMap<&'a str, Source<'a>>,
}

struct Source<'a> {
    words: &'a [CaptionWord],
    /// The middle of each word, in seconds.
    middles: Vec<f64>,
    /// The middles never go back, so they can be searched.
    in_order: bool,
}

impl<'a> Source<'a> {
    fn new(words: &'a [CaptionWord]) -> Self {
        let middles: Vec<_> = words
            .iter()
            .map(|word| (word.start + word.end) / 2.0)
            .collect();
        Self {
            words,
            in_order: middles.is_sorted(),
            middles,
        }
    }

    /// The words with their middle in [from, to) seconds.
    fn between(&self, from: f64, to: f64) -> impl Iterator<Item = (usize, &'a CaptionWord)> {
        let (first, end) = if self.in_order {
            let first = self.middles.partition_point(|middle| *middle < from);
            let end = self.middles.partition_point(|middle| *middle < to);
            (first, end.max(first))
        } else {
            (0, self.words.len())
        };
        (first..end)
            .filter(move |index| (from..to).contains(&self.middles[*index]))
            .map(|index| (index, &self.words[index]))
    }
}

impl<'a> Sources<'a> {
    fn new(transcripts: &Transcripts<'a>, fps: f64) -> Self {
        let words = transcripts
            .iter()
            .map(|(media, words)| (*media, Source::new(words)));
        Self {
            fps,
            words: words.collect(),
        }
    }

    /// Adds the words `item` plays from frame `start` on, as heard in `clip`. Nothing is said in a
    /// clip that plays backwards.
    fn play(&self, item: &'a Item, start: Frame, clip: &'a str, heard: &mut Vec<HeardWord<'a>>) {
        let media = item.media.as_deref().filter(|_| item.reverse != Some(true));
        let Some((media, source)) = media.and_then(|media| Some((media, self.words.get(media)?)))
        else {
            return;
        };
        let first_frame = item.in_frame.unwrap_or(0.0);
        let end_frame = first_frame + item.source_span();
        let local = |frame: Frame| item.local_frame(frame - first_frame);
        for (index, word) in source.between(first_frame / self.fps, end_frame / self.fps) {
            let first = (word.start * self.fps + FRAME_SLACK).floor();
            let last = (word.end * self.fps - FRAME_SLACK).ceil();
            let from = local(first).floor().max(0.0);
            let to = local(last).ceil().max(from + 1.0).min(item.duration);
            heard.push(HeardWord {
                clip,
                via: (item.id != clip).then_some(item.id.as_str()),
                media,
                index,
                from: start + from,
                to: start + to,
            });
        }
    }
}
