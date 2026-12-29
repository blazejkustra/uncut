use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde_json::{Value, json};
use uncut_core::subtitles::SubtitleFormat;
use uncut_media::probe::{Probe, check_path, describe_failure, probe_file, project_probe};
use uncut_media::tools::Tools;
use uncut_media::{MediaKind, Poster, make_poster};
use uncut_model::{Canvas, JsonField, Media, Op, Project, ProjectLut};
use uncut_protocol::{
    CanvasSize, DropPlace, FailedFile, ImportJob, ImportPhase, ImportResult, ImportedFile,
    ImportedSubtitles, ImportedTimeline, Refusal, SkippedFile,
};

use super::luts::{self, Lut};
use super::names::{all_ids, camera_name, media_id};
use super::place::{Dropped, dropped};
use super::subtitles::{Subtitles, Tracks};
use super::timelines::{self, Built, Timeline};
use super::{Brought, Came, Jobs, Request, Tell, TurnImport, canvas, subtitles};
use crate::paths::name_of;
use crate::refusals;
use crate::service::ProjectThread;
use crate::subtitles::remember_sources;

const POSTERS_AT_ONCE: usize = 2;
const ALREADY_THERE: &str = "Already in the project.";

pub(super) struct Importer {
    pub tools: Tools,
    pub jobs: Jobs,
    pub project: ProjectThread,
    pub is_stopping: Arc<AtomicBool>,
}

/// A file of the import, at its place in the list the user gave.
pub(super) struct File {
    pub at: usize,
    pub path: String,
    pub real: PathBuf,
    /// A clip of an imported timeline plays it.
    pub is_of_timeline: bool,
}

struct Probed {
    file: File,
    probe: Probe,
}

struct Added {
    media: Media,
    probe: Probe,
}

fn is_name_taken(name: &str, project: &Project, added: &[Added]) -> bool {
    let known = project.media.iter().map(|media| &media.name);
    let new = added.iter().map(|added| &added.media.name);
    known.chain(new).any(|it| it == name)
}

/// What the files turned out to be.
struct Found {
    media: Vec<Probed>,
    subtitles: Vec<Subtitles>,
    luts: Vec<Lut>,
    timeline: Option<Timeline>,
}

/// What the edit brought in.
#[derive(Default)]
struct Imported {
    edit: Option<(i64, Arc<Project>)>,
    media: Vec<Added>,
    subtitles: Vec<(usize, ImportedSubtitles)>,
    luts: Vec<Arc<ProjectLut>>,
    timeline: Option<ImportedTimeline>,
    /// Taken from the first video.
    canvas: Option<CanvasSize>,
    note: Option<String>,
}

/// What didn't come in, with the places in the list.
#[derive(Default)]
pub(super) struct Left {
    skipped: Vec<(usize, SkippedFile)>,
    failed: Vec<(usize, FailedFile)>,
}

impl Left {
    pub fn skip(&mut self, at: usize, path: &str) {
        let reason = ALREADY_THERE.to_string();
        let path = path.to_string();
        self.skipped.push((at, SkippedFile { path, reason }));
    }

    pub fn fail(&mut self, at: usize, path: &str, message: impl Into<String>) {
        let path = path.to_string();
        let message = message.into();
        self.failed.push((at, FailedFile { path, message }));
    }
}

fn in_order<T>(mut list: Vec<(usize, T)>) -> Vec<T> {
    list.sort_by_key(|(at, _)| *at);
    list.into_iter().map(|(_, file)| file).collect()
}

impl Importer {
    pub fn run(&self, request: &Request, mut tell: Option<Tell>) {
        let imported = catch_unwind(AssertUnwindSafe(|| self.import(request, &mut tell)));
        let error = match imported {
            Ok(Ok(())) => return,
            Ok(Err(refusal)) => refusal.message,
            Err(_) => "The import stopped unexpectedly.".to_string(),
        };
        if let Some(tell) = tell {
            let _ = tell.send(Err(error.clone()));
        }
        self.update(&request.job, |job| {
            job.phase = ImportPhase::Failed;
            job.error = Some(error);
        });
    }

    fn update(&self, id: &str, change: impl FnOnce(&mut ImportJob)) {
        self.jobs.update(|jobs| {
            if let Some(job) = jobs.iter_mut().find(|job| job.id == id) {
                change(job);
            }
        });
    }

    fn import(&self, request: &Request, tell: &mut Option<Tell>) -> Result<(), Refusal> {
        let mut left = Left::default();
        let files = usable(&request.paths, &mut left);
        let (timeline, files) = timelines::take(files, request, &mut left);
        let (luts, files) = luts::take(files, &mut left);
        let brought_along = files.iter().filter(|file| file.is_of_timeline).count();
        let total = request.paths.len() + brought_along;
        self.update(&request.job, |job| {
            job.phase = ImportPhase::Probing;
            job.total = total;
        });
        let (subtitles, files): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|file| SubtitleFormat::of_name(&file.path).is_some());
        let subtitles = subtitles.into_iter();
        let subtitles = subtitles.filter_map(|file| subtitles::read(file, &mut left));
        let subtitles = subtitles.collect();
        let media = self.probe(request, files, total, &mut left)?;
        let found = Found {
            media,
            subtitles,
            luts,
            timeline,
        };
        self.update(&request.job, |job| {
            job.phase = ImportPhase::Adding;
            job.probed = total;
        });
        let (imported, left) = self.add(request, found, left)?;
        if let Some(tell) = tell.take() {
            let _ = tell.send(Ok(came(&imported, &left)));
        }
        self.make_posters(request, &imported.media);
        let subtitles = in_order(imported.subtitles);
        if !subtitles.is_empty() {
            let paths = subtitles.iter().map(|it| Path::new(&it.path));
            remember_sources(&request.opening.folder, paths);
        }
        let files = imported.media.into_iter().map(imported_file).collect();
        self.update(&request.job, |job| {
            job.phase = ImportPhase::Done;
            job.result = Some(ImportResult {
                imported: files,
                subtitles: (!subtitles.is_empty()).then_some(subtitles),
                timeline: imported.timeline,
                canvas: imported.canvas,
                note: imported.note,
                skipped: in_order(left.skipped),
                failed: in_order(left.failed),
            });
        });
        Ok(())
    }

    fn check_stop(&self) -> Result<(), Refusal> {
        if self.is_stopping.load(Ordering::Relaxed) {
            Err(refusals::closing())
        } else {
            Ok(())
        }
    }

    fn probe(
        &self,
        request: &Request,
        files: Vec<File>,
        total: usize,
        left: &mut Left,
    ) -> Result<Vec<Probed>, Refusal> {
        let already = total - files.len();
        let mut probed = Vec::new();
        for (done, file) in files.into_iter().enumerate() {
            self.check_stop()?;
            check_turn(request.turn.as_ref())?;
            match probe_file(&self.tools, Path::new(&file.path)) {
                Ok(probe) => probed.push(Probed { file, probe }),
                Err(error) => left.fail(file.at, &file.path, describe_failure(&error)),
            }
            self.update(&request.job, |job| job.probed = already + done + 1);
        }
        Ok(probed)
    }

    /// Adds the media in one edit of the project the import was started in.
    fn add(
        &self,
        request: &Request,
        found: Found,
        mut left: Left,
    ) -> Result<(Imported, Left), Refusal> {
        let opening = request.opening.clone();
        let wishes = Wishes {
            brought: request.brought.clone(),
            is_relative: request.brought.is_some()
                || request.turn.as_ref().is_some_and(|turn| turn.is_relative),
            place: request.place.clone(),
            turn: request.turn.clone(),
        };
        let result = self.project.ask_and_wait(move |desk| {
            let mut imported = Imported::default();
            let mut has_matched = false;
            check_turn(wishes.turn.as_ref())?;
            let turn = wishes.turn.as_ref().map(|asked| asked.turn.as_str());
            imported.edit = desk.edit_in(&opening, turn, |project, folder| {
                let plan = Plan::new(project, folder, found, &wishes, &mut left);
                let (ops, note) = plan.ops(project);
                imported.note = note;
                let edit = (ops, plan.summary());
                has_matched = plan.canvas.is_some();
                let canvas = plan.canvas.as_ref().filter(|_| plan.timeline.is_none());
                imported.canvas = canvas.map(size_of);
                imported.media = plan.added;
                imported.subtitles = plan.subtitles.added;
                imported.luts = plan.luts;
                imported.timeline = plan.timeline.map(|built| built.timeline);
                edit
            })?;
            if has_matched {
                canvas::settle(&opening.folder);
            }
            Ok((imported, left))
        });
        result.unwrap_or_else(|| Err(refusals::stopped()))
    }

    fn make_posters(&self, request: &Request, added: &[Added]) {
        let folder = &request.opening.folder;
        let pictures = added.iter().filter(|it| it.media.kind != MediaKind::Audio);
        self.update(&request.job, |job| {
            job.phase = ImportPhase::Posters;
            job.posters_total = pictures.clone().count();
        });
        let pictures = Mutex::new(pictures);
        let make_next = || {
            let next = || {
                let mut pictures = pictures.lock().unwrap_or_else(PoisonError::into_inner);
                pictures.next()
            };
            while let Some(added) = next() {
                if self.check_stop().is_err() {
                    return;
                }
                if self.has_made_poster(folder, added) {
                    self.update(&request.job, |job| job.posters_done += 1);
                }
            }
        };
        thread::scope(|scope| {
            for _ in 0..POSTERS_AT_ONCE {
                scope.spawn(make_next);
            }
        });
    }

    fn has_made_poster(&self, folder: &Path, added: &Added) -> bool {
        let poster = Poster {
            project: folder,
            media_id: &added.media.id,
            path: &folder.join(&added.media.path),
            kind: added.media.kind,
            seconds: added.probe.duration_seconds,
        };
        let made = make_poster(&self.tools, &poster);
        made.is_ok_and(|poster| poster.is_some())
    }
}

fn check_turn(turn: Option<&TurnImport>) -> Result<(), Refusal> {
    match turn.is_some_and(|turn| turn.work.is_cancelled()) {
        true => Err(refusals::import_ended()),
        false => Ok(()),
    }
}

fn size_of(canvas: &Canvas) -> CanvasSize {
    CanvasSize {
        width: canvas.width,
        height: canvas.height,
        fps: canvas.fps,
        background: None,
    }
}

/// The files that are there, each once.
fn usable(paths: &[String], left: &mut Left) -> Vec<File> {
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    for (at, path) in paths.iter().enumerate() {
        if let Err(problem) = check_path(Path::new(path)) {
            left.fail(at, path, problem);
            continue;
        }
        let real = real(Path::new(path));
        if seen.insert(real.clone()) {
            let path = path.clone();
            files.push(File {
                at,
                path,
                real,
                is_of_timeline: false,
            });
        } else {
            left.skip(at, path);
        }
    }
    files
}

pub(super) fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_path_buf())
}

/// A file uploaded into the project is stored relative to it, so that it moves along with it.
fn is_upload(path: &str, folder: &Path) -> bool {
    Path::new(path).starts_with(folder.join("media").join("uploads"))
}

/// How the files go into the project.
struct Wishes {
    brought: Option<Brought>,
    /// Files in the project's folder are named from there.
    is_relative: bool,
    place: Option<DropPlace>,
    turn: Option<TurnImport>,
}

impl Wishes {
    fn name(&self) -> Option<&String> {
        let brought = self.brought.as_ref().map(|brought| &brought.name);
        brought.or_else(|| self.turn.as_ref()?.name.as_ref())
    }
}

fn came(imported: &Imported, left: &Left) -> Came {
    let media = imported.media.iter().map(|added| added.media.clone());
    Came {
        edit: imported.edit.clone(),
        media: media.collect(),
        subtitles: in_order(imported.subtitles.clone()),
        luts: imported.luts.clone(),
        timeline: imported.timeline.clone(),
        skipped: in_order(left.skipped.clone()),
        failed: in_order(left.failed.clone()),
    }
}

struct Plan {
    added: Vec<Added>,
    canvas: Option<Canvas>,
    subtitles: Tracks,
    luts: Vec<Arc<ProjectLut>>,
    timeline: Option<Built>,
    dropped: Option<Dropped>,
}

impl Plan {
    fn new(
        project: &Arc<Project>,
        folder: &Path,
        found: Found,
        wishes: &Wishes,
        left: &mut Left,
    ) -> Self {
        let probes = found.media.iter().map(|it| &it.probe);
        let timeline = found.timeline;
        let is_fitting = timeline.is_some() && timelines::has_room(project);
        let canvas = match &timeline {
            Some(timeline) if is_fitting => timeline.canvas(project),
            _ if canvas::is_pending(folder, project) => canvas::matched(project, probes),
            _ => None,
        };
        let fps = canvas.as_ref().unwrap_or(&project.canvas).fps;
        let stored = |media: &Arc<Media>| real(&folder.join(&media.path));
        let known = project.media.iter().map(|media| (stored(media), media));
        let known: HashMap<_, _> = known.collect();
        let mut taken = all_ids(project);
        let mut added = Vec::new();
        let mut on_timeline = Vec::new();
        let mut to_play: HashMap<PathBuf, Media> = HashMap::new();
        for (real, media) in &known {
            let media = timelines::at_rate(media, project.canvas.fps, fps);
            to_play.insert(real.clone(), media);
        }
        for Probed { file, probe } in found.media {
            if file.is_of_timeline && !is_fitting {
                continue;
            }
            if let Some(media) = known.get(&file.real) {
                match wishes.place {
                    Some(_) => on_timeline.push(Media::clone(media)),
                    None => left.skip(file.at, &file.path),
                }
                continue;
            }
            let base = Path::new(&file.path).file_name().unwrap_or_default();
            let base = base.to_string_lossy();
            let name = match wishes.name() {
                Some(name) => name.clone(),
                None => camera_name(&base)
                    .filter(|name| !is_name_taken(name, project, &added))
                    .unwrap_or_else(|| base.into_owned()),
            };
            let id = media_id(&name, &mut taken);
            let path = if wishes.is_relative || is_upload(&file.path, folder) {
                stored_path(&file.path, folder)
            } else {
                file.path
            };
            let mut media = Media::new(id, probe.kind, name, path);
            media.source = wishes.brought.as_ref().map(|it| it.source.clone());
            media.probe = Some(project_probe(&probe, fps));
            to_play.insert(file.real, media.clone());
            on_timeline.push(media.clone());
            added.push(Added { media, probe });
        }
        let timeline =
            timeline.and_then(|timeline| timeline.build(project, &to_play, &mut taken, left));
        let canvas = canvas.filter(|_| timeline.is_some() || !added.is_empty());
        let subtitles = subtitles::tracks(project, &found.subtitles, &mut taken, left);
        let luts = luts::new_ones(project, found.luts, left);
        let shaped = shaped(project, canvas.as_ref());
        let on_timeline: Vec<&Media> = on_timeline.iter().collect();
        let place = wishes.place.as_ref().filter(|_| timeline.is_none());
        let dropped = place.and_then(|place| dropped(&shaped, &on_timeline, place, &mut taken));
        Self {
            added,
            canvas,
            subtitles,
            luts,
            timeline,
            dropped,
        }
    }

    fn ops(&self, project: &Arc<Project>) -> (Vec<Value>, Option<String>) {
        let canvas = self.canvas.as_ref();
        let canvas = canvas.map(
            |canvas| json!({ "op": "update_project", "set": { "canvas": canvas.to_value() } }),
        );
        let media = self.added.iter();
        let media = media.map(|it| json!({ "op": "add_media", "media": it.media.to_value() }));
        let subtitles = self.subtitles.ops.iter().map(JsonField::to_value);
        let timeline = self.timeline.iter();
        let timeline = timeline.flat_map(|built| built.ops(project, self.canvas.as_ref()));
        let ops = canvas.into_iter().chain(media).chain(subtitles);
        let ops = ops.chain(luts::op(project, &self.luts)).chain(timeline);
        let Some(dropped) = &self.dropped else {
            return (ops.collect(), None);
        };
        let ops = ops.filter_map(|op| Op::from_value(op).ok()).collect();
        let shaped = shaped(project, self.canvas.as_ref());
        let placed = dropped.after(&shaped, ops);
        let ops = placed.ops.iter().map(JsonField::to_value);
        (ops.collect(), placed.note)
    }

    fn summary(&self) -> String {
        if let Some(dropped) = &self.dropped {
            return dropped.summary.clone();
        }
        if let Some(built) = &self.timeline {
            let name = name_of(Path::new(&built.timeline.path));
            return format!("Import timeline {name}");
        }
        let (media, subtitles, luts) = (&*self.added, &*self.subtitles.added, &*self.luts);
        match (media, subtitles, luts) {
            ([only], [], []) => format!("Import {}", only.media.name),
            ([], [(_, only)], []) => {
                format!("Import subtitles {}", name_of(Path::new(&only.path)))
            }
            ([], [], [only]) => format!("Import LUT {}", only.name),
            _ => format!(
                "Import {} files",
                media.len() + subtitles.len() + luts.len()
            ),
        }
    }
}

/// The project with the size and rate of its first video.
fn shaped(project: &Arc<Project>, canvas: Option<&Canvas>) -> Arc<Project> {
    canvas.map_or_else(
        || Arc::clone(project),
        |canvas| {
            Arc::new(Project {
                canvas: canvas.clone(),
                ..Project::clone(project)
            })
        },
    )
}

fn stored_path(path: &str, folder: &Path) -> String {
    let inside = Path::new(path).strip_prefix(folder).ok();
    let inside =
        inside.filter(|inside| !inside.components().any(|part| part == Component::ParentDir));
    inside.map_or_else(|| path.to_string(), |inside| inside.display().to_string())
}

fn imported_file(added: Added) -> ImportedFile {
    let via = serde_json::to_value(added.probe.via).unwrap_or_default();
    ImportedFile {
        path: added.media.path,
        id: added.media.id,
        name: added.media.name,
        via: via.as_str().unwrap_or_default().to_string(),
    }
}
