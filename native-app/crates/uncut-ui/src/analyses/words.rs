//! What the words of a media say besides themselves, and a cut that waits for the sound to be
//! measured.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui::{AsyncApp, Context, WeakEntity};
use uncut_core::transcript::{FillerKind, LEAST_PAUSE, Speech, fillers_of, pauses_of};
use uncut_model::Id;
use uncut_protocol::{AnalysisPhase, AnalyzerName};

use super::Analyses;

/// The fillers and the pauses among the words, by the place of a word.
#[derive(Debug, Default)]
pub struct Marks {
    pub fillers: HashMap<usize, FillerKind>,
    /// The seconds of quiet after a word.
    pub pauses: HashMap<usize, f64>,
}

impl Marks {
    pub fn of(speech: &Speech) -> Self {
        let words = &speech.transcript.words;
        let fillers = fillers_of(words, speech.transcript.language.as_deref());
        let fillers = fillers.iter().flat_map(|filler| {
            (filler.index..filler.index + filler.words).map(|index| (index, filler.kind))
        });
        let pauses = pauses_of(words, &speech.sounds(), LEAST_PAUSE);
        let mut quiet = HashMap::new();
        for pause in pauses.iter().filter(|pause| pause.edge.is_none()) {
            if let Some(word) = pause.after {
                *quiet.entry(word).or_default() += pause.end - pause.start;
            }
        }
        Self {
            fillers: fillers.collect(),
            pauses: quiet,
        }
    }
}

/// How long a cut waits for the loudness it asked for.
const PATIENCE: Duration = Duration::from_secs(20);
const LOOKS_EVERY: Duration = Duration::from_millis(100);

impl Analyses {
    /// The media whose silences nobody has measured yet, and might.
    pub fn to_measure(&self, media: &[Id]) -> Vec<Id> {
        let is_open = |id: &&Id| {
            let speech = self.transcribed.get(*id);
            speech.is_some_and(|speech| !speech.is_measured) && !self.unmeasured.contains(*id)
        };
        media.iter().filter(is_open).cloned().collect()
    }

    /// Notes the media whose loudness didn't come, and says which are still on their way.
    fn still_measured(&mut self, media: &[Id], cx: &Context<Self>) -> Vec<Id> {
        let left = self.to_measure(media);
        let is_over = |id: &Id| {
            let jobs = self.jobs_of(id, cx);
            let last = jobs
                .filter(|job| job.analyzer == AnalyzerName::Loudness)
                .last();
            last.is_some_and(|job| {
                matches!(job.phase, AnalysisPhase::Failed | AnalysisPhase::Cancelled)
            })
        };
        let (over, left): (Vec<Id>, Vec<Id>) = left.into_iter().partition(is_over);
        self.unmeasured.extend(over);
        left
    }

    /// Measures the sound of these media before a cut, so that it follows what is heard. Without
    /// a result in time the words' own edges have to do.
    pub fn measure(
        this: WeakEntity<Self>,
        media: Vec<Id>,
        cx: &AsyncApp,
    ) -> impl Future<Output = ()> + use<> {
        let mut cx = cx.clone();
        async move { Self::wait_for_loudness(&this, media, &mut cx).await }
    }

    async fn wait_for_loudness(this: &WeakEntity<Self>, media: Vec<Id>, cx: &mut AsyncApp) {
        let asked = this.update(cx, |this, cx| {
            let wanted = this.to_measure(&media);
            for id in &wanted {
                this.start(id, &[AnalyzerName::Loudness], cx);
            }
            wanted
        });
        let Ok(asked) = asked else { return };
        let since = Instant::now();
        while since.elapsed() < PATIENCE {
            let left = this.update(cx, |this, cx| this.still_measured(&asked, cx));
            if left.is_ok_and(|left| left.is_empty()) {
                return;
            }
            cx.background_executor().timer(LOOKS_EVERY).await;
        }
    }
}
