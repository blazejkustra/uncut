//! What is known of the media of the open project: words, silences and beats, the jobs that find
//! them, and the speech models.

mod kept;
mod levels;
mod speech_models;
mod words;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use gpui::{Context, Entity, SharedString, Task, Window};
use tokio::sync::mpsc;
use uncut_core::plan::BeatMap;
use uncut_core::transcript::Transcribed;
use uncut_model::{Id, Media, MediaKind};
use uncut_protocol::{
    AnalysisAt, AnalysisCancel, AnalysisJob, AnalysisJobs, AnalysisPhase, AnalysisStage,
    AnalysisStart, Analyze, AnalyzerName, Client, Nothing, Subscription, TranscriptionState,
    TranscriptionStates, WaitsFor, call, subscribe,
};

pub use self::kept::Spoken;
use self::kept::{Beating, Told};
use self::levels::Level;
pub use self::speech_models::{amount, download_of, is_ready, wanted_model};
pub use self::words::Marks;
use crate::session::{Session, Switched};

pub struct Analyses {
    client: Arc<dyn Client>,
    session: Entity<Session>,
    jobs: Vec<AnalysisJob>,
    /// Jobs whose results were read again.
    read: HashSet<String>,
    models: Option<TranscriptionState>,
    spoken: HashMap<Id, Spoken>,
    transcribed: Arc<Transcribed>,
    beating: HashMap<Id, Beating>,
    beats: Arc<BeatMap>,
    levels: HashMap<Id, Level>,
    /// Media whose loudness couldn't be measured. A cut doesn't wait for them again.
    unmeasured: HashSet<Id>,
    /// Counts up with every result that came, for what is worked out from them.
    pub version: u64,
    /// Media that wait until their transcription is asked for.
    to_transcribe: Vec<Id>,
    /// Why the last request wasn't taken.
    pub problem: Option<SharedString>,
    _jobs: Subscription,
    _models: Subscription,
}

pub fn is_active(job: &AnalysisJob) -> bool {
    matches!(job.phase, AnalysisPhase::Queued | AnalysisPhase::Running)
}

/// What a job does, in words.
pub fn in_words(job: &AnalysisJob) -> String {
    let percent = (job.progress * 100.0).round();
    let is_speech = job.analyzer == AnalyzerName::Transcript;
    match (job.phase, job.waiting, job.stage) {
        (_, Some(WaitsFor::Export), None) => "Waiting for the export to finish".to_string(),
        (AnalysisPhase::Queued, None, _) if is_speech => "Waiting to transcribe".to_string(),
        (AnalysisPhase::Queued, None, _) => "Waiting to analyse".to_string(),
        (_, _, Some(AnalysisStage::Model)) => format!("Downloading the speech model… {percent} %"),
        _ => {
            let work = match job.analyzer {
                AnalyzerName::Transcript => "Transcribing",
                AnalyzerName::Beats => "Finding the beats",
                AnalyzerName::Video => "Analysing the picture",
                AnalyzerName::Loudness => "Analysing the sound",
            };
            format!("{work}… {percent} %")
        }
    }
}

/// What can be found out about a media.
pub fn analyzers_for(media: &Media) -> Vec<AnalyzerName> {
    let probe = media.probe.as_ref();
    let is_silent = probe.is_some_and(|probe| probe.has_audio == Some(false));
    let has_sound = media.kind != MediaKind::Image && !is_silent;
    let sound = [
        AnalyzerName::Loudness,
        AnalyzerName::Beats,
        AnalyzerName::Transcript,
    ];
    let mut all = Vec::new();
    if has_sound {
        all.extend(sound);
    }
    if media.kind == MediaKind::Video {
        all.push(AnalyzerName::Video);
    }
    all
}

pub fn wire_name(analyzer: AnalyzerName) -> &'static str {
    match analyzer {
        AnalyzerName::Loudness => "loudness",
        AnalyzerName::Video => "video",
        AnalyzerName::Transcript => "transcript",
        AnalyzerName::Beats => "beats",
    }
}

impl Analyses {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let jobs = subscribe::<AnalysisJobs>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(Ok(jobs)) = receive.recv().await {
                if this.update(cx, |this, cx| this.take(jobs, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let (send, mut receive) = mpsc::unbounded_channel();
        let models = subscribe::<TranscriptionStates>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(Ok(models)) = receive.recv().await {
                let taken = this.update(cx, |this, cx| {
                    this.models = Some(models);
                    cx.notify();
                });
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.subscribe(session, |this, _, _: &Switched, cx| this.switch(cx))
            .detach();
        Self {
            client,
            session: session.clone(),
            jobs: Vec::new(),
            read: HashSet::new(),
            models: None,
            spoken: HashMap::new(),
            transcribed: Arc::default(),
            beating: HashMap::new(),
            beats: Arc::default(),
            levels: HashMap::new(),
            unmeasured: HashSet::new(),
            version: 0,
            to_transcribe: Vec::new(),
            problem: None,
            _jobs: jobs,
            _models: models,
        }
    }

    fn switch(&mut self, cx: &mut Context<Self>) {
        self.spoken.clear();
        self.transcribed = Arc::default();
        self.beating.clear();
        self.beats = Arc::default();
        self.levels.clear();
        self.unmeasured.clear();
        self.to_transcribe.clear();
        self.problem = None;
        self.version += 1;
        cx.notify();
    }

    fn take(&mut self, jobs: Vec<AnalysisJob>, cx: &mut Context<Self>) {
        if self.jobs == jobs {
            return;
        }
        self.jobs = jobs;
        self.read_finished(cx);
        cx.notify();
    }

    /// Reads the results again that a finished job has changed.
    fn read_finished(&mut self, cx: &mut Context<Self>) {
        let dir = self.dir(cx);
        let done = self.jobs.iter().filter(|job| {
            job.phase == AnalysisPhase::Done
                && Some(&job.project_dir) == dir.as_ref()
                && !self.read.contains(&job.id)
        });
        let done: Vec<AnalysisJob> = done.cloned().collect();
        for job in done {
            self.read.insert(job.id);
            let mut media = job.media_ids;
            if !media.contains(&job.media_id) {
                media.push(job.media_id);
            }
            for id in media {
                match job.analyzer {
                    AnalyzerName::Transcript | AnalyzerName::Loudness => {
                        self.words_changed(&id, job.analyzer, cx);
                        self.level_changed(&id, cx);
                    }
                    AnalyzerName::Beats => self.beats_changed(&id, cx),
                    AnalyzerName::Video => {}
                }
            }
        }
    }

    fn dir(&self, cx: &gpui::App) -> Option<String> {
        let open = self.session.read(cx).open();
        open.map(|open| open.snapshot.dir.clone())
    }

    /// The jobs of the open project about one media that wait or run.
    pub fn active<'a>(
        &'a self,
        media: &'a str,
        cx: &'a gpui::App,
    ) -> impl Iterator<Item = &'a AnalysisJob> {
        self.jobs_of(media, cx).filter(|job| is_active(job))
    }

    /// The jobs of the open project about one media, oldest first.
    pub fn jobs_of<'a>(
        &'a self,
        media: &'a str,
        cx: &'a gpui::App,
    ) -> impl Iterator<Item = &'a AnalysisJob> {
        let open = self.session.read(cx).open();
        let dir = open.map(|open| open.snapshot.dir.as_str());
        self.jobs.iter().filter(move |job| {
            let is_ours = Some(job.project_dir.as_str()) == dir;
            is_ours && (job.media_id == media || job.media_ids.iter().any(|id| id == media))
        })
    }

    /// Why the newest try to find this out failed, until another one starts.
    pub fn failure(&self, media: &str, analyzer: AnalyzerName, cx: &gpui::App) -> Option<String> {
        let jobs = self.jobs_of(media, cx);
        let last = jobs.filter(|job| job.analyzer == analyzer).last()?;
        let why = last.error.clone();
        (last.phase == AnalysisPhase::Failed)
            .then(|| why.unwrap_or_else(|| "It couldn't be analysed.".to_string()))
    }

    /// Whether the words of a media are on their way.
    pub fn is_transcribing(&self, media: &str, cx: &gpui::App) -> bool {
        let mut active = self.active(media, cx);
        self.to_transcribe.iter().any(|id| id == media)
            || active.any(|job| job.analyzer == AnalyzerName::Transcript)
    }

    /// One after another, in this order.
    pub fn transcribe(&mut self, media: Vec<Id>, cx: &mut Context<Self>) {
        let is_going = !self.to_transcribe.is_empty();
        self.to_transcribe.extend(media);
        if !is_going {
            self.transcribe_next(cx);
        }
        cx.notify();
    }

    fn transcribe_next(&mut self, cx: &mut Context<Self>) {
        let Some(next) = self.to_transcribe.first().cloned() else {
            return;
        };
        let started = self.ask(&next, &[AnalyzerName::Transcript], cx);
        cx.spawn(async move |this, cx| {
            started.await;
            this.update(cx, |this, cx| {
                if this.to_transcribe.first() == Some(&next) {
                    this.to_transcribe.remove(0);
                    this.transcribe_next(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn start(&mut self, media: &str, analyzers: &[AnalyzerName], cx: &mut Context<Self>) {
        self.ask(media, analyzers, cx).detach();
    }

    fn ask(&mut self, media: &str, analyzers: &[AnalyzerName], cx: &mut Context<Self>) -> Task<()> {
        self.problem = None;
        cx.notify();
        let asked = Analyze {
            media_id: media.to_string(),
            analyzers: Some(
                analyzers
                    .iter()
                    .map(|it| wire_name(*it).to_string())
                    .collect(),
            ),
            again: Some(true),
        };
        let started = call::<AnalysisStart>(&self.client, asked);
        let (media, wanted) = (media.to_string(), analyzers.to_vec());
        cx.spawn(async move |this, cx| {
            let started = started.await;
            this.update(cx, |this, cx| {
                match started {
                    Ok(started) => {
                        let there = started.iter().filter(|it| it.job_id.is_none());
                        for analyzer in there.map(|it| it.analyzer).collect::<Vec<_>>() {
                            this.is_there(&media, analyzer, cx);
                        }
                    }
                    Err(refusal) => {
                        if wanted.contains(&AnalyzerName::Loudness) {
                            this.unmeasured.insert(media);
                        }
                        this.problem = Some(refusal.message.into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
    }

    fn is_there(&mut self, media: &str, analyzer: AnalyzerName, cx: &mut Context<Self>) {
        match analyzer {
            AnalyzerName::Beats => self.beats_changed(media, cx),
            AnalyzerName::Transcript | AnalyzerName::Loudness => {
                self.words_changed(media, analyzer, cx);
            }
            AnalyzerName::Video => {}
        }
    }

    pub fn cancel(&mut self, job: &str, cx: &mut Context<Self>) {
        let asked = AnalysisAt {
            job_id: job.to_string(),
        };
        self.order::<AnalysisCancel>(asked, cx);
    }

    /// Asks for something whose answer comes with the feeds. A refusal is kept to be shown.
    fn order<M>(&mut self, input: M::Input, cx: &mut Context<Self>)
    where
        M: uncut_protocol::Method<Output = ()>,
    {
        self.problem = None;
        let answer = call::<M>(&self.client, input);
        cx.spawn(async move |this, cx| {
            if let Err(refusal) = answer.await {
                this.update(cx, |this, cx| {
                    this.problem = Some(refusal.message.into());
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    pub fn dismiss_problem(&mut self, cx: &mut Context<Self>) {
        if self.problem.take().is_some() {
            cx.notify();
        }
    }

    #[cfg(feature = "driver")]
    pub fn all(&self) -> &[AnalysisJob] {
        &self.jobs
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.is_reading() || self.is_reading_levels()
    }
}
