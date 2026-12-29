//! The imports of the server: how far they are, and which files it couldn't take.

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, Context, Entity, Window};
use tokio::sync::mpsc;
use uncut_media::probe::VIDEO_EXTENSIONS;
use uncut_protocol::{
    CanvasSize, ImportJob, ImportPhase, ImportResult, ImportedTimeline, MediaJobs, Nothing,
    Subscription, subscribe,
};

use crate::exports::file_name;
use crate::left_out;
use crate::parts::{Popups, Toast};
use crate::session::{OF_EDIT, Session};

const CAUSE: &str = "imports";

/// An import that is done sooner isn't worth a toast.
const QUIET_FOR: Duration = Duration::from_millis(400);

pub struct Imports {
    session: Entity<Session>,
    jobs: Vec<ImportJob>,
    announced: Option<Announced>,
    /// The colour tables that were asked for, by their job. Nothing else shows that they are here.
    tables: Vec<(String, Vec<String>)>,
    _updates: Subscription,
}

struct Announced {
    job: String,
    toast: usize,
}

fn is_active(job: &ImportJob) -> bool {
    !matches!(job.phase, ImportPhase::Done | ImportPhase::Failed)
}

/// What became of files that aren't in the project now.
fn left_out(result: &ImportResult) -> Option<String> {
    let failed = result.failed.iter().map(|it| (&it.path, &it.message));
    let skipped = result.skipped.iter().map(|it| (&it.path, &it.reason));
    let mut left: Vec<_> = failed.chain(skipped).collect();
    let (path, why) = left.pop()?;
    let name = file_name(path);
    Some(match left.len() {
        0 => format!("{name} wasn't added. {why}"),
        others => format!("{name} and {others} more weren't added. {why}"),
    })
}

/// What a timeline that was built has lost, and which files its clips miss.
fn lost(timeline: &ImportedTimeline, result: &ImportResult) -> Vec<String> {
    let failed = result.failed.iter().map(|it| {
        if it.path == timeline.path {
            it.message.clone()
        } else {
            format!("{}: {}", file_name(&it.path), it.message)
        }
    });
    failed.collect()
}

fn built(job: &ImportJob) -> Option<(String, Vec<String>)> {
    let result = job.result.as_ref()?;
    let timeline = result.timeline.as_ref()?;
    let name = file_name(&timeline.path).to_string();
    Some((name, lost(timeline, result)))
}

fn timeline_toast(name: String, lost: Vec<String>) -> Toast {
    let done = format!("{name} is on the timeline.");
    let toast = Toast::new(left_out::summary(&done, &lost));
    if lost.is_empty() {
        return toast;
    }
    let see = Rc::new(move |window: &mut Window, cx: &mut App| {
        left_out::open(&name, &lost, window, cx);
    });
    toast.action("See all", see)
}

fn outcome(job: &ImportJob) -> Option<Toast> {
    let toast = match built(job) {
        Some((name, lost)) => timeline_toast(name, lost),
        None => Toast::error(trouble(job)?).about(CAUSE),
    };
    Some(toast.of(&job.project_dir))
}

/// "The project is 1280 × 720 at 30 fps now, like shot.mp4"
fn new_format(result: &ImportResult) -> Option<String> {
    let CanvasSize {
        width, height, fps, ..
    } = result.canvas.as_ref()?;
    let is_video = |path: &str| {
        let ending = Path::new(path).extension()?.to_str()?.to_lowercase();
        Some(VIDEO_EXTENSIONS.contains(&ending.as_str()))
    };
    let mut imported = result.imported.iter();
    let first = imported.find(|it| is_video(&it.path) == Some(true));
    let like = first.map_or("its first clip", |first| file_name(&first.path));
    Some(format!(
        "The project is {width} × {height} at {fps} fps now, like {like}"
    ))
}

/// Whether a file becomes a look of the project, which Media doesn't show.
pub fn is_table(path: &str) -> bool {
    let ending = Path::new(path).extension();
    ending.is_some_and(|ending| ending.eq_ignore_ascii_case("cube"))
}

fn new_tables(asked: &[String], result: &ImportResult) -> Option<String> {
    let was_left = |path: &String| {
        let failed = result.failed.iter().any(|it| it.path == *path);
        failed || result.skipped.iter().any(|it| it.path == *path)
    };
    let mut new = asked.iter().filter(|path| !was_left(path));
    let name = file_name(new.next()?);
    Some(match new.count() {
        0 => format!("{name} is a look of this project now"),
        more => format!("{name} and {more} more are looks of this project now"),
    })
}

fn trouble(job: &ImportJob) -> Option<String> {
    match job.phase {
        ImportPhase::Failed => {
            let why = job.error.as_deref().unwrap_or("Try again.");
            Some(format!("The files weren't added. {why}"))
        }
        ImportPhase::Done => left_out(job.result.as_ref()?),
        _ => None,
    }
}

impl Imports {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<MediaJobs>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(Ok(jobs)) = receive.recv().await {
                let taken = this.update_in(cx, |this, window, cx| this.take(jobs, window, cx));
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            session: session.clone(),
            jobs: Vec::new(),
            announced: None,
            tables: Vec::new(),
            _updates: updates,
        }
    }

    fn take(&mut self, jobs: Vec<ImportJob>, window: &mut Window, cx: &mut Context<Self>) {
        if jobs.iter().any(|job| self.is_new_here(job, cx)) {
            Popups::settle(CAUSE, window, cx);
        }
        for job in &jobs {
            let was_active = self.jobs.iter().any(|it| it.id == job.id && is_active(it));
            if !was_active || job.agent == Some(true) {
                continue;
            }
            let format = job.result.as_ref().and_then(new_format);
            if let Some(format) = format {
                let toast = Toast::new(format).of(&job.project_dir);
                Popups::toast(toast, window, cx);
            }
            let note = job.result.as_ref().and_then(|result| result.note.clone());
            if let Some(note) = note {
                let toast = Toast::new(note).of(&job.project_dir).about(OF_EDIT);
                Popups::toast(toast, window, cx);
            }
            if let Some(toast) = outcome(job) {
                Popups::toast(toast, window, cx);
            }
        }
        if self.jobs != jobs {
            self.jobs = jobs;
            cx.notify();
        }
        self.tell_tables(window, cx);
        let announced = self.announced.as_ref();
        let is_over = announced.is_some_and(|it| !self.is_running(&it.job));
        if is_over && let Some(over) = self.announced.take() {
            Popups::withdraw_toast(over.toast, window, cx);
        }
    }

    fn is_new_here(&self, job: &ImportJob, cx: &App) -> bool {
        let is_known = self.jobs.iter().any(|it| it.id == job.id);
        !is_known && self.session.read(cx).is_open_at(&job.project_dir)
    }

    /// Says when the `.cube` files among these are looks of the project.
    pub fn expect_tables(
        &mut self,
        job: &str,
        paths: &[String],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tables: Vec<String> = paths.iter().filter(|it| is_table(it)).cloned().collect();
        if !tables.is_empty() {
            self.tables.push((job.to_string(), tables));
            self.tell_tables(window, cx);
        }
    }

    fn tell_tables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let jobs = &self.jobs;
        let over = self.tables.extract_if(.., |(job, _)| {
            jobs.iter().any(|it| it.id == *job && !is_active(it))
        });
        for (job, tables) in over.collect::<Vec<_>>() {
            let done = self.jobs.iter().find(|it| it.id == job);
            let Some(done) = done else { continue };
            let result = done.result.as_ref();
            if let Some(news) = result.and_then(|result| new_tables(&tables, result)) {
                let toast = Toast::new(news).of(&done.project_dir);
                Popups::toast(toast, window, cx);
            }
        }
    }

    /// Whether an import is done or has failed.
    pub fn is_over(&self, job: &str) -> bool {
        let mut jobs = self.jobs.iter();
        jobs.any(|it| it.id == job && !is_active(it))
    }

    fn is_running(&self, job: &str) -> bool {
        self.jobs.iter().any(|it| it.id == job && is_active(it))
    }

    /// Says that files are on their way, unless they are here in a moment.
    pub fn announce(&self, job: String, count: usize, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(QUIET_FOR).await;
            this.update_in(cx, |this, window, cx| {
                if this.is_running(&job) {
                    let text = match count {
                        1 => "Bringing in 1 file".to_string(),
                        _ => format!("Bringing in {count} files"),
                    };
                    let toast = Popups::toast(Toast::new(text), window, cx);
                    this.announced = Some(Announced { job, toast });
                }
            })
            .ok();
        })
        .detach();
    }

    /// How many files of the open project were looked at, and of how many.
    pub fn progress(&self, cx: &gpui::App) -> Option<(usize, usize)> {
        let open = self.session.read(cx).open()?;
        let jobs = self.jobs.iter().filter(|job| is_active(job));
        let here = jobs.filter(|job| job.project_dir == open.snapshot.dir);
        let sum = here.fold((0, 0), |sum, job| (sum.0 + job.probed, sum.1 + job.total));
        (sum.1 > 0).then_some(sum)
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self) -> bool {
        self.jobs.iter().any(is_active)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uncut_protocol::{FailedFile, ImportedFile};

    fn failed(name: &str) -> FailedFile {
        FailedFile {
            path: format!("/tmp/{name}"),
            message: "It has no pictures or sound.".to_string(),
        }
    }

    #[test]
    fn colour_tables_that_came_are_named() {
        let mut result = ImportResult::default();
        let asked = ["/tmp/Warm.cube", "/tmp/Cold.CUBE"].map(String::from);
        assert!(asked.iter().all(|path| is_table(path)));
        let both = "Warm.cube and 1 more are looks of this project now";
        assert_eq!(new_tables(&asked, &result).as_deref(), Some(both));
        result.failed.push(failed("Warm.cube"));
        let one = "Cold.CUBE is a look of this project now";
        assert_eq!(new_tables(&asked, &result).as_deref(), Some(one));
    }

    #[test]
    fn the_new_format_names_the_video_that_set_it() {
        let file = |name: &str| ImportedFile {
            path: format!("/tmp/{name}"),
            id: name.to_string(),
            name: name.to_string(),
            via: "native".to_string(),
        };
        let canvas = serde_json::json!({ "width": 1280, "height": 720, "fps": 30 });
        let result = ImportResult {
            imported: vec![file("holiday.heic"), file("take.MP4")],
            canvas: serde_json::from_value(canvas).unwrap(),
            ..ImportResult::default()
        };
        let said = "The project is 1280 × 720 at 30 fps now, like take.MP4";
        assert_eq!(new_format(&result).as_deref(), Some(said));
    }

    #[test]
    fn files_left_out_are_named() {
        let mut result = ImportResult::default();
        assert_eq!(left_out(&result), None);
        result.failed = vec![failed("a.mov")];
        let one = "a.mov wasn't added. It has no pictures or sound.";
        assert_eq!(left_out(&result).as_deref(), Some(one));
        result.failed.push(failed("b.mov"));
        let two = "b.mov and 1 more weren't added. It has no pictures or sound.";
        assert_eq!(left_out(&result).as_deref(), Some(two));
    }
}
