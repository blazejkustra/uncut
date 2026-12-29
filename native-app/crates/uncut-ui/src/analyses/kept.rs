//! Results that were read from the service, and are read again when a job changes them.

use std::sync::Arc;

use gpui::{AppContext as _, Context, SharedString};
use serde_json::Value;
use uncut_core::transcript::Speech;
use uncut_model::Id;
use uncut_protocol::{AnalysisCached, AnalyzerName, CachedAnalysis, Refusal, call};

use super::{Analyses, Marks};

/// The words of a media, as far as they are here.
pub enum Spoken {
    Reading,
    /// It has no sound.
    Silent,
    /// Nobody has transcribed it.
    Missing,
    Failed(SharedString),
    /// Its words are in the transcripts.
    Here(Arc<Marks>),
}

pub(super) enum Beating {
    Reading,
    Read,
    /// It is asked for again with the next change.
    Failed,
}

pub(super) type Told = Result<Option<Value>, Refusal>;

const UNREADABLE: &str = "Couldn't read the transcript.";

impl Analyses {
    pub(super) fn cached(
        &self,
        media: &str,
        analyzer: AnalyzerName,
        without: &[&str],
    ) -> impl Future<Output = Told> + use<> {
        let asked = CachedAnalysis {
            media_id: media.to_string(),
            analyzer,
            omit: (!without.is_empty())
                .then(|| without.iter().map(|it| (*it).to_string()).collect()),
        };
        let answer = call::<AnalysisCached>(&self.client, asked);
        async move { Ok(answer.await?.result) }
    }

    pub(super) fn is_reading(&self) -> bool {
        let is_open = |spoken: &Spoken| matches!(spoken, Spoken::Reading);
        self.spoken.values().any(is_open)
            || self
                .beating
                .values()
                .any(|it| matches!(it, Beating::Reading))
    }

    pub fn spoken(&self, media: &str) -> Option<&Spoken> {
        self.spoken.get(media)
    }

    /// The words of every media that has some here.
    pub fn transcribed(&self) -> &Arc<uncut_core::transcript::Transcribed> {
        &self.transcribed
    }

    /// Reads the words of the media that weren't asked for yet.
    pub fn need_words(&mut self, media: &[Id], cx: &mut Context<Self>) {
        for id in media {
            if !self.spoken.contains_key(id) {
                self.read_words(id, cx);
            }
        }
    }

    pub(super) fn words_changed(
        &mut self,
        media: &str,
        analyzer: AnalyzerName,
        cx: &mut Context<Self>,
    ) {
        let is_wanted = match (self.spoken.get(media), analyzer) {
            (None | Some(Spoken::Reading), _) => analyzer == AnalyzerName::Transcript,
            (Some(Spoken::Here(_)), _) => true,
            (Some(_), analyzer) => analyzer == AnalyzerName::Transcript,
        };
        if is_wanted {
            self.read_words(media, cx);
        }
    }

    /// Reads the words and the silences. What was here stays until they come.
    pub fn read_words(&mut self, media: &str, cx: &mut Context<Self>) {
        if !matches!(self.spoken.get(media), Some(Spoken::Here(_))) {
            self.spoken.insert(media.to_string(), Spoken::Reading);
        }
        let transcript = self.cached(media, AnalyzerName::Transcript, &[]);
        let loudness = self.cached(media, AnalyzerName::Loudness, &[]);
        let (id, dir) = (media.to_string(), self.dir(cx));
        cx.spawn(async move |this, cx| {
            let transcript = transcript.await;
            let loudness = loudness.await.ok().flatten();
            let read = cx.background_spawn(async move { understand(transcript, loudness) });
            let (spoken, speech) = read.await;
            this.update(cx, |this, cx| {
                if this.dir(cx) == dir {
                    this.keep_words(id, spoken, speech, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn keep_words(
        &mut self,
        media: Id,
        spoken: Spoken,
        speech: Option<Speech>,
        cx: &mut Context<Self>,
    ) {
        let transcribed = Arc::make_mut(&mut self.transcribed);
        match speech {
            Some(speech) => transcribed.insert(media.clone(), speech),
            None => transcribed.remove(&media),
        };
        self.spoken.insert(media, spoken);
        self.version += 1;
        cx.notify();
    }

    /// The seconds of each media at which its beats are.
    pub fn beats(&self) -> &Arc<uncut_core::plan::BeatMap> {
        &self.beats
    }

    /// Reads the beats of the media that weren't read yet.
    pub fn need_beats(&mut self, media: &[Id], cx: &mut Context<Self>) {
        for id in media {
            if matches!(self.beating.get(id), None | Some(Beating::Failed)) {
                self.read_beats(id, cx);
            }
        }
    }

    pub(super) fn beats_changed(&mut self, media: &str, cx: &mut Context<Self>) {
        self.read_beats(media, cx);
    }

    fn read_beats(&mut self, media: &str, cx: &mut Context<Self>) {
        self.beating.insert(media.to_string(), Beating::Reading);
        let found = self.cached(media, AnalyzerName::Beats, &["onsets"]);
        let (id, dir) = (media.to_string(), self.dir(cx));
        cx.spawn(async move |this, cx| {
            let found = found.await;
            this.update(cx, |this, cx| {
                if this.dir(cx) == dir {
                    this.keep_beats(id, found, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn keep_beats(&mut self, media: Id, found: Told, cx: &mut Context<Self>) {
        let state = match &found {
            Ok(_) => Beating::Read,
            Err(_) => Beating::Failed,
        };
        self.beating.insert(media.clone(), state);
        let result = found.ok().flatten().unwrap_or_default();
        let beats = result["beats"].as_array().into_iter().flatten();
        let beats: Vec<f64> = beats.filter_map(Value::as_f64).collect();
        let before = self.beats.get(&media).map_or(&[][..], Vec::as_slice);
        if before == beats {
            return;
        }
        let map = Arc::make_mut(&mut self.beats);
        match beats.is_empty() {
            true => map.remove(&media),
            false => map.insert(media, beats),
        };
        self.version += 1;
        cx.notify();
    }
}

fn understand(transcript: Told, loudness: Option<Value>) -> (Spoken, Option<Speech>) {
    let transcript = match transcript {
        Err(_) => return (Spoken::Failed(UNREADABLE.into()), None),
        Ok(None) => return (Spoken::Missing, None),
        Ok(Some(transcript)) => transcript,
    };
    match Speech::from_analyses(&transcript, loudness.as_ref()) {
        None => (Spoken::Silent, None),
        Some(speech) => (Spoken::Here(Arc::new(Marks::of(&speech))), Some(speech)),
    }
}
