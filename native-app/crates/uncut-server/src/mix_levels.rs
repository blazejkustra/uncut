//! Measures the sounds whose loudness the mix of the open project depends on: those that others
//! duck under, and those that noise is taken out of.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Weak};

use tokio::sync::Notify;
use tokio::task::spawn_blocking;
use uncut_analysis::{Analyzer, Target, Wish};
use uncut_core::Timeline;
use uncut_core::sound::measured_media;
use uncut_engine::MediaLibrary;
use uncut_model::Id;
use uncut_protocol::{AnalysisJob, AnalysisPhase, AnalyzerName, ExportJob, ExportPhase};

use crate::analyses::Analyses;
use crate::footage::Footage;
use crate::service::{Hub, Service, Shown, ShownProject};

impl Service {
    /// For a window that plays the open project. `tell` is called when the levels of more sounds
    /// are known.
    pub fn measure_for_the_mix(&self, tell: impl Fn() + Send + Sync + 'static) {
        let core = self.core();
        let wake = Arc::<Notify>::default();
        let projects = core.shown.snapshots.listen(Arc::clone(&wake));
        let analysed = core.analyses.jobs.listen(Arc::clone(&wake));
        let exported = core.exports.jobs().listen(Arc::clone(&wake));
        let mut levels = MixLevels {
            shown: Arc::clone(&core.shown),
            footage: self.footage(),
            analyses: Arc::downgrade(&core.analyses),
            analysed: Arc::clone(&core.analyses.jobs),
            exported: Arc::clone(core.exports.jobs()),
            seen: None,
            needed: Vec::new(),
            asked: HashSet::new(),
            unknown: HashSet::new(),
            ended: HashSet::new(),
        };
        core.runtime.spawn(async move {
            loop {
                wake.notified().await;
                projects.newest();
                analysed.newest();
                exported.newest();
                let looking = spawn_blocking(move || {
                    let has_news = levels.look();
                    (levels, has_news)
                });
                let Ok((looked, has_news)) = looking.await else {
                    return;
                };
                levels = looked;
                if has_news {
                    tell();
                }
            }
        });
    }
}

struct MixLevels {
    shown: Arc<Shown>,
    footage: Footage,
    analyses: Weak<Analyses>,
    analysed: Arc<Hub<Vec<AnalysisJob>>>,
    exported: Arc<Hub<Vec<ExportJob>>>,
    /// The opening and the revision that were looked at last.
    seen: Option<(u64, i64)>,
    needed: Vec<Id>,
    /// Each is analysed once while the project is open.
    asked: HashSet<Id>,
    /// Those of them that had no levels.
    unknown: HashSet<Id>,
    /// The jobs that were over the last time.
    ended: HashSet<String>,
}

impl MixLevels {
    /// Reads files. Says whether the player can know more than before.
    fn look(&mut self) -> bool {
        let open = self.shown.project();
        let now = open.as_ref().map(|open| (open.opening, open.revision));
        if now != self.seen {
            self.follow(open.as_ref());
            self.seen = now;
        }
        open.is_some_and(|open| self.has_news_of(&open.folder))
    }

    fn follow(&mut self, open: Option<&ShownProject>) {
        if open.map(|open| open.opening) != self.seen.map(|(opening, _)| opening) {
            self.asked.clear();
            self.unknown.clear();
        }
        self.needed = open.map_or_else(Vec::new, |open| {
            measured_media(&Timeline::new(&open.project))
        });
        let Some(open) = open else { return };
        for media in self.needed.clone() {
            if self.asked.insert(media.clone()) && self.footage.envelope(&media).is_none() {
                self.measure(open, &media);
                self.unknown.insert(media);
            }
        }
    }

    fn measure(&self, open: &ShownProject, id: &str) {
        let media = open.project.media.iter().find(|media| media.id == id);
        if let (Some(media), Some(analyses)) = (media, self.analyses.upgrade()) {
            let target = Target::of(&open.folder, &open.project, media);
            analyses
                .queue
                .request(&target, Analyzer::Loudness, Wish::default());
        }
    }

    /// An export measures what its mix needs without an analysis that would be a job.
    fn has_news_of(&mut self, folder: &Path) -> bool {
        let analysed = self.analysed.now();
        let analysed = analysed
            .iter()
            .filter(|job| is_measured(job) && Path::new(&job.project_dir) == folder);
        let exported = self.exported.now();
        let exported = exported
            .iter()
            .filter(|job| is_over(job) && Path::new(&job.project_dir) == folder);
        let concerns_the_mix = |job: &AnalysisJob| {
            let mut media = job.media_ids.iter().chain([&job.media_id]);
            media.any(|media| self.needed.contains(media))
        };
        let is_new = |id: &String| !self.ended.contains(id);
        let is_measured = analysed
            .clone()
            .any(|job| is_new(&job.id) && concerns_the_mix(job));
        let is_exported = exported.clone().any(|job| is_new(&job.id));
        let analysed = analysed.map(|job| job.id.clone());
        self.ended = analysed.chain(exported.map(|job| job.id.clone())).collect();
        let has_found = (is_measured || is_exported) && self.finds_unknown();
        is_measured || has_found
    }

    /// Whether there are levels now of a sound that had none.
    fn finds_unknown(&mut self) -> bool {
        let before = self.unknown.len();
        let footage = &self.footage;
        self.unknown
            .retain(|media| footage.envelope(media).is_none());
        self.unknown.len() < before
    }
}

fn is_measured(job: &AnalysisJob) -> bool {
    job.analyzer == AnalyzerName::Loudness && job.phase == AnalysisPhase::Done
}

fn is_over(job: &ExportJob) -> bool {
    matches!(
        job.phase,
        ExportPhase::Done | ExportPhase::Failed | ExportPhase::Cancelled
    )
}
