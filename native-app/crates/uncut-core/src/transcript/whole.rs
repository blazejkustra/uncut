use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use uncut_compat::number::to_fixed;
use uncut_model::{CaptionMode, CaptionWord, Id, Item, ItemType, MediaKind, Project};

use super::cut::{CutWords, TextCutRequest};
use super::heard::{HeardWord, words_in, words_on_main};
use super::scope::{Speakers, TranscriptScope};
use super::spans::count;
use super::speech::Speech;
use crate::captions::CaptionsRequest;
use crate::plan::{Desk, Plan, Planned, with_graphic_retime};
use crate::source::media_of;

/// The speech of each media, by its id.
pub type Transcribed = HashMap<Id, Speech>;

/// An edit that cuts by text in every media it's asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TranscriptCut {
    pub plan: Plan,
    /// The frames that go.
    pub removed: f64,
    pub words: usize,
    pub pauses: usize,
    pub fillers: usize,
    /// The fillers that stay because they touch the words around them.
    pub stuck_fillers: usize,
    pub notes: Vec<String>,
}

/// An item off the main track whose words can be read.
#[derive(Clone, Debug, PartialEq)]
pub struct SourceChoice {
    pub item: Id,
    pub label: String,
    pub scope: TranscriptScope,
}

/// The captions to make.
#[derive(Clone, Debug, PartialEq)]
pub struct CaptionsAsked {
    pub mode: CaptionMode,
    /// The text style they're drawn in.
    pub look: String,
    /// One of the caption styles, over the look.
    pub style: Option<String>,
}

/// An edit that makes captions.
#[derive(Clone, Debug, PartialEq)]
pub struct Captioned {
    pub plan: Plan,
    /// The captions, in the order of their media.
    pub items: Vec<Id>,
    pub is_remade: bool,
}

struct Step<'a> {
    media: &'a str,
    request: TextCutRequest,
}

/// The words of a project where they are heard, ready to be put on the timeline.
#[derive(Clone, Debug, Default)]
pub struct HeardWords(HashMap<Id, Vec<CaptionWord>>);

impl HeardWords {
    pub fn new(transcribed: &Transcribed) -> Self {
        let heard = transcribed.iter();
        Self(
            heard
                .map(|(media, speech)| (media.clone(), speech.heard().words))
                .collect(),
        )
    }

    /// Every word on the main track in edit order, or those of a scope in timeline order.
    pub fn on_timeline<'a>(
        &'a self,
        project: &'a Project,
        scope: Option<&TranscriptScope>,
    ) -> Vec<HeardWord<'a>> {
        let is_read = |media: &Id| scope.is_none_or(|scope| scope.media == *media);
        let words = self.0.iter().filter(|(media, _)| is_read(media));
        let words = words
            .map(|(media, words)| (media.as_str(), words.as_slice()))
            .collect();
        match scope {
            Some(scope) => {
                let items: HashSet<_> = scope.items.iter().map(String::as_str).collect();
                words_in(project, &words, &items)
            }
            None => words_on_main(project, &words),
        }
    }
}

impl Desk {
    /// The items off the main track with speech, one for each scope.
    pub fn source_choices(&self) -> Vec<SourceChoice> {
        let speakers = Speakers::new(self);
        let mut seen = HashSet::new();
        let mut choices = Vec::new();
        for spot in self.spots().filter(|spot| !spot.is_main()) {
            if matches!(spot.item.item_type, ItemType::Captions | ItemType::Text) {
                continue;
            }
            let Some(scope) = speakers.scope(&spot.item.id) else {
                continue;
            };
            if !seen.insert((scope.media.clone(), scope.items.clone())) {
                continue;
            }
            let media = media_of(self.project(), spot.item).map(|media| &media.name);
            let name = spot.item.name.as_ref().or(media);
            choices.push(SourceChoice {
                item: spot.item.id.clone(),
                label: format!("{}, {}", name.unwrap_or(&spot.item.id), spot.track.name),
                scope,
            });
        }
        choices
    }

    /// The clips of the main track that can say something, in edit order, each with the media its
    /// words come from.
    pub fn speaking_on_main(&self) -> Vec<(Id, Id)> {
        let speakers = Speakers::new(self);
        let clips = self.spots().filter(|spot| {
            let has_media = spot
                .item
                .media
                .as_ref()
                .is_some_and(|media| !media.is_empty());
            spot.is_main() && spot.item.item_type == ItemType::Clip && has_media
        });
        let speaking = clips.filter_map(|clip| {
            let media = self.speech_media(&speakers, clip.item)?;
            Some((clip.item.id.clone(), media.clone()))
        });
        speaking.collect()
    }

    /// The media heard on the main track, in edit order.
    pub fn media_on_main(&self) -> Vec<Id> {
        let mut heard: Vec<Id> = Vec::new();
        for (_, media) in self.speaking_on_main() {
            if !heard.contains(&media) {
                heard.push(media);
            }
        }
        heard
    }

    /// The media a main clip's words come from: its microphone's, or its own when it may have sound.
    fn speech_media<'a>(&'a self, speakers: &Speakers<'a>, clip: &'a Item) -> Option<&'a Id> {
        if let Some(speaker) = speakers.of(clip)
            && speaker.id != clip.id
            && speaker.media != clip.media
        {
            return speaker.media.as_ref();
        }
        let media = media_of(self.project(), clip)?;
        let probe = media.probe.as_ref();
        let is_silent = probe.is_some_and(|probe| probe.has_audio == Some(false));
        (media.kind != MediaKind::Image && !is_silent).then_some(&media.id)
    }

    /// Cuts the words picked in the transcript, each only out of the clip it was picked in.
    pub fn cut_words(
        &self,
        transcribed: &Transcribed,
        picked: &[HeardWord],
        scope: Option<&TranscriptScope>,
    ) -> Planned<TranscriptCut> {
        if picked.is_empty() {
            return Err("Select words in the transcript to cut them.".to_owned());
        }
        let mut steps: Vec<Step> = Vec::new();
        for words in picked.chunk_by(|a, b| a.clip == b.clip) {
            let first = &words[0];
            let last = words.iter().map(|word| word.index).max();
            let range = CutWords {
                from: first.index as f64,
                to: last.unwrap_or(first.index) as f64,
                clip: Some(first.clip.to_owned()),
            };
            match steps.iter_mut().find(|step| step.media == first.media) {
                Some(step) => step.request.words.push(range),
                None => steps.push(Step {
                    media: first.media,
                    request: TextCutRequest {
                        words: vec![range],
                        items: scope.map(|scope| scope.items.clone()),
                        by_hand: true,
                        ..TextCutRequest::default()
                    },
                }),
            }
        }
        self.cut_steps(transcribed, steps, |cut, only, seconds| {
            only.unwrap_or_else(|| format!("Cut {} ({seconds} s)", count(cut.words, "word")))
        })
    }

    /// Removes the pauses at least `least` seconds long from everything that is read.
    pub fn remove_pauses(
        &self,
        transcribed: &Transcribed,
        least: f64,
        scope: Option<&TranscriptScope>,
    ) -> Planned<TranscriptCut> {
        let request = TextCutRequest {
            pauses: Some(least),
            by_hand: true,
            ..TextCutRequest::default()
        };
        self.cut_everywhere(transcribed, request, scope, |cut, _, seconds| {
            format!("Removed {} ({seconds} s)", count(cut.pauses, "pause"))
        })
    }

    /// Removes the sounds without a meaning from everything that is read.
    pub fn remove_fillers(
        &self,
        transcribed: &Transcribed,
        scope: Option<&TranscriptScope>,
    ) -> Planned<TranscriptCut> {
        let request = TextCutRequest {
            fillers: true,
            by_hand: true,
            ..TextCutRequest::default()
        };
        self.cut_everywhere(transcribed, request, scope, |cut, _, seconds| {
            format!("Removed {} ({seconds} s)", count(cut.fillers, "filler"))
        })
    }

    fn cut_everywhere(
        &self,
        transcribed: &Transcribed,
        mut request: TextCutRequest,
        scope: Option<&TranscriptScope>,
        summary: impl Fn(&TranscriptCut, Option<String>, String) -> String,
    ) -> Planned<TranscriptCut> {
        request.items = scope.map(|scope| scope.items.clone());
        let media = self.media_read(scope);
        let steps = media.iter().map(|media| Step {
            media,
            request: request.clone(),
        });
        self.cut_steps(transcribed, steps.collect(), summary)
    }

    fn media_read(&self, scope: Option<&TranscriptScope>) -> Vec<Id> {
        scope.map_or_else(|| self.media_on_main(), |scope| vec![scope.media.clone()])
    }

    /// One cut after another, each on what the one before left, as one edit.
    fn cut_steps(
        &self,
        transcribed: &Transcribed,
        steps: Vec<Step>,
        summary: impl Fn(&TranscriptCut, Option<String>, String) -> String,
    ) -> Planned<TranscriptCut> {
        let mut whole = TranscriptCut::default();
        let mut summaries = Vec::new();
        let mut current = Arc::clone(self.project());
        for step in steps {
            let Some(speech) = transcribed.get(step.media) else {
                continue;
            };
            let cut = Desk::new(current.clone()).cut_text(step.media, speech, &step.request)?;
            whole.notes.extend(cut.notes);
            whole.stuck_fillers += cut.stuck_fillers;
            if cut.plan.is_empty() {
                continue;
            }
            whole.removed += cut.removed;
            for part in &cut.cuts {
                whole.pauses += part.pauses;
                whole.fillers += part.fillers;
                whole.words += part.words.map_or(0, |(first, last)| last - first + 1);
            }
            whole.plan.ops.extend(cut.plan.ops);
            summaries.push(cut.plan.summary);
            current = cut.project;
        }
        if whole.plan.is_empty() {
            return Ok(whole);
        }
        let only = summaries.pop().filter(|_| summaries.is_empty());
        let seconds = to_fixed(whole.removed / self.project().canvas.fps, 1);
        whole.plan.summary = summary(&whole, only, seconds);
        let ops = std::mem::take(&mut whole.plan.ops);
        whole.plan.ops = with_graphic_retime(self.project(), ops).ops;
        Ok(whole)
    }

    /// Makes captions for every media that is read and transcribed, or makes them again.
    pub fn make_all_captions(
        &self,
        transcribed: &Transcribed,
        asked: &CaptionsAsked,
        scope: Option<&TranscriptScope>,
    ) -> Planned<Captioned> {
        let mut made = Captioned {
            plan: Plan::default(),
            items: Vec::new(),
            is_remade: false,
        };
        let mut current = Arc::clone(self.project());
        for media in self.media_read(scope) {
            let speech = transcribed.get(&media);
            let Some(speech) = speech.filter(|speech| !speech.transcript.words.is_empty()) else {
                continue;
            };
            let request = CaptionsRequest {
                mode: Some(asked.mode.to_string()),
                look: Some(asked.look.clone()),
                style: asked.style.clone(),
                ..CaptionsRequest::new(media)
            };
            let desk = Desk::new(current);
            let captions = desk.make_captions(speech, &request)?;
            current = desk.draft(&captions.plan.ops)?;
            made.plan.ops.extend(captions.plan.ops);
            made.items.push(captions.item);
            made.is_remade |= captions.is_remade;
        }
        if made.plan.is_empty() {
            return Err(match scope {
                Some(_) => "Transcribe it first: captions are made from the transcript.",
                None => {
                    "Transcribe the speech on the main track first: captions are made from the \
                     transcript."
                }
            }
            .to_owned());
        }
        let is_one_remade = made.is_remade && made.items.len() == 1;
        let summary = if is_one_remade {
            "Remake captions"
        } else {
            "Make captions"
        };
        made.plan.summary = summary.to_owned();
        Ok(made)
    }
}
