//! The search in what is said and seen in the media of every project.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tempfile::TempPath;
use tokio::runtime::Handle;
use tokio::sync::{Notify, Semaphore};
use uncut_analysis::footage::{
    Hit, Indexer, ProjectFootage, SCAN_DELAY, Source, Status, Store, Surroundings, WaitsFor,
};
use uncut_analysis::{Analyzer, TargetKind, Wish};
use uncut_media::jpeg_filter;
use uncut_media::tools::{Limits, Outcome, Tools, run};
use uncut_protocol::{
    Answer, FootageFound, FootageHit, FootageKind, FootagePhase, FootageSearch, FootageSource,
    FootageStatus, FootageWait, MediaOfProject,
};
use uncut_store::Recents;
use uuid::Uuid;

use crate::analyses::Analyses;
use crate::paths::plain;
use crate::recent_media::id_of;
use crate::refusals;
use crate::service::{Core, Hub, Order, Shown};

const USUALLY_FOUND: f64 = 30.0;
const MOST_FOUND: f64 = 1000.0;
const PICTURES_AT_ONCE: usize = 2;
const LONGEST_PICTURE: Duration = Duration::from_secs(20);

pub(crate) struct FootageIndex {
    pub indexer: Indexer,
    pub statuses: Arc<Hub<FootageStatus>>,
    shown: Arc<Shown>,
    tools: Tools,
    pictures: PathBuf,
    drawing: Semaphore,
}

impl FootageIndex {
    pub fn start(
        data_folder: &Path,
        analyses: &Arc<Analyses>,
        shown: &Arc<Shown>,
        tools: Tools,
        order: &Arc<Order>,
    ) -> io::Result<Self> {
        std::fs::create_dir_all(data_folder)?;
        let pictures = data_folder.join("footage-index").join("thumbs");
        let recents = Recents::in_folder(data_folder);
        let statuses = Hub::new(order, shown_status(Status::default()));
        let told = Arc::clone(&statuses);
        let (asking, cancelling) = (Arc::clone(analyses), Arc::clone(analyses));
        let surroundings = Surroundings {
            recent_projects: Box::new(move || {
                let recents = recents.all().into_iter();
                let recents = recents.filter(|recent| !recent.is_missing);
                recents.map(|recent| (recent.folder, recent.name)).collect()
            }),
            request: Box::new(move |target| {
                let requested = asking
                    .queue
                    .request(target, Analyzer::Transcript, Wish::default());
                requested.into()
            }),
            cancel_job: Box::new(move |job| cancelling.queue.cancel(job)),
            on_status: Box::new(move |status| told.set(shown_status(status))),
            pictures: pictures.clone(),
            scan_delay: SCAN_DELAY,
        };
        let store = Store::open(&data_folder.join("footage-index.db"));
        Ok(Self {
            indexer: Indexer::start(store, surroundings)?,
            statuses,
            shown: Arc::clone(shown),
            tools,
            pictures,
            drawing: Semaphore::new(PICTURES_AT_ONCE),
        })
    }

    /// Hears of the open project and of the transcripts as they change.
    pub fn follow(self: &Arc<Self>, analyses: &Arc<Analyses>, on: &Handle) {
        let wake = Arc::<Notify>::default();
        let projects = self.shown.snapshots.listen(Arc::clone(&wake));
        let jobs = analyses.jobs.listen(Arc::clone(&wake));
        let (index, analyses) = (Arc::downgrade(self), Arc::downgrade(analyses));
        on.spawn(async move {
            loop {
                wake.notified().await;
                let (Some(index), Some(analyses)) = (index.upgrade(), analyses.upgrade()) else {
                    return;
                };
                if projects.newest().is_some() {
                    index.look_at_the_project();
                }
                if jobs.newest().is_some() {
                    index.indexer.jobs_changed(&analyses.queue.jobs());
                }
            }
        });
    }

    fn look_at_the_project(&self) {
        let open = self.shown.project();
        let open = open.map(|open| ProjectFootage::of(&open.folder, &open.project));
        self.indexer.project_changed(open);
    }

    fn search(&self, asked: &FootageSearch) -> Vec<FootageHit> {
        let limit = asked.limit.filter(|limit| !limit.is_nan());
        let limit = limit.unwrap_or(USUALLY_FOUND).clamp(0.0, MOST_FOUND) as usize;
        let found = self.indexer.search(&asked.query, asked.this_project, limit);
        let found = found.unwrap_or_else(|error| {
            tracing::warn!("the footage index couldn't be searched: {error}");
            Vec::new()
        });
        found.into_iter().map(shown_hit).collect()
    }

    /// A small picture of a clip at a second, kept once it is made. The file is the one that the
    /// index knows, never one that was asked for.
    pub async fn picture(&self, fingerprint: &str, second: u32) -> Option<Vec<u8>> {
        let place = self.indexer.places(fingerprint).ok()?.into_iter();
        let mut place = place.filter(|place| place.kind != TargetKind::Audio);
        let place = place.next()?;
        let file = self.pictures.join(format!("{fingerprint}-{second}s.jpg"));
        if let Ok(kept) = tokio::fs::read(&file).await {
            return Some(kept);
        }
        let _drawing = self.drawing.acquire().await.ok()?;
        let second = if place.kind == TargetKind::Image {
            0
        } else {
            second
        };
        let tools = self.tools.clone();
        let drawing = tokio::task::spawn_blocking(move || draw(&tools, &place.path, second, &file));
        drawing.await.ok()?
    }
}

fn draw(tools: &Tools, clip: &Path, second: u32, file: &Path) -> Option<Vec<u8>> {
    let folder = file.parent()?;
    std::fs::create_dir_all(folder).ok()?;
    let part = folder.join(format!(".{}.jpg", Uuid::new_v4()));
    let part = TempPath::try_from_path(part).ok()?;
    let filter = jpeg_filter(tools, clip, "scale=256:-2");
    let command = tools.ffmpeg_measuring(clip, &["-ss", &second.to_string()]);
    let mut command = command.ok()?;
    command
        .args(["-v", "error", "-frames:v", "1", "-vf", &filter])
        .args(["-q:v", "5"])
        .arg(&part);
    let drawn = run(command, &Limits::new(LONGEST_PICTURE, 0));
    if !matches!(drawn, Outcome::Done { code: 0, .. }) {
        return None;
    }
    let picture = std::fs::read(&part).ok()?;
    let _ = part.persist(file);
    Some(picture)
}

pub(crate) fn search(core: &Arc<Core>, asked: FootageSearch) -> Answer<FootageFound> {
    with_index(core, move |index| FootageFound {
        hits: index.search(&asked),
    })
}

pub(crate) fn start(core: &Arc<Core>) -> Answer<()> {
    with_index(core, |index| warn_of(index.indexer.begin()))
}

pub(crate) fn cancel(core: &Arc<Core>) -> Answer<()> {
    with_index(core, |index| warn_of(index.indexer.cancel()))
}

/// Answers for the project as the calls before leave it, whether the index has heard of it yet or
/// not.
fn with_index<T: Send + 'static>(
    core: &Arc<Core>,
    work: impl FnOnce(&FootageIndex) -> T + Send + 'static,
) -> Answer<T> {
    let settled = core.project.ask(|_| Ok(()));
    let (index, runtime) = (Arc::clone(&core.footage), core.runtime.clone());
    Box::pin(async move {
        settled.await?;
        let working = runtime.spawn_blocking(move || {
            index.look_at_the_project();
            work(&index)
        });
        working.await.map_err(|_| refusals::closing())
    })
}

fn warn_of(result: uncut_analysis::footage::StoreResult<()>) {
    if let Err(error) = result {
        tracing::warn!("the footage index: {error}");
    }
}

fn shown_hit(hit: Hit) -> FootageHit {
    let Hit {
        moment,
        place,
        is_here,
    } = hit;
    let path = plain(&place.path);
    FootageHit {
        id: moment.id,
        fingerprint: moment.fingerprint,
        source: match moment.source {
            Source::Speech => FootageSource::Speech,
            Source::Visual => FootageSource::Visual,
        },
        start: moment.start,
        end: moment.end,
        before: moment.before,
        matched: moment.matched,
        after: moment.after,
        recent: id_of(&path),
        path: path.display().to_string(),
        name: place.name,
        kind: match place.kind {
            TargetKind::Video => FootageKind::Video,
            TargetKind::Image => FootageKind::Image,
            TargetKind::Audio => FootageKind::Audio,
        },
        project: MediaOfProject {
            dir: place.project_folder.display().to_string(),
            name: place.project_name,
        },
        media: is_here.then_some(place.media),
    }
}

fn shown_status(status: Status) -> FootageStatus {
    FootageStatus {
        phase: if status.is_running {
            FootagePhase::Running
        } else {
            FootagePhase::Idle
        },
        clips: status.counts.clips,
        indexed: status.counts.indexed,
        failed: status.failed as u32,
        everywhere: status.counts.everywhere,
        progress: status.progress,
        current: status.current,
        waiting: status.waits_for.map(|waits_for| match waits_for {
            WaitsFor::Export => FootageWait::Export,
            WaitsFor::Model => FootageWait::Model,
        }),
        error: status.error,
        revision: status.revision,
    }
}
