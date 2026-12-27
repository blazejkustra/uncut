//! Copies of the open project's footage, made in the background: small ones of what is heavy to
//! play, and backwards ones for reversed clips. Exports and playback go first.

mod backwards;
mod runs;
mod small;
mod table;
#[cfg(target_os = "macos")]
mod worker;

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tokio::runtime::Handle;
use tokio::sync::Notify;
use uncut_core::source::ReversedRange;
use uncut_media::tools::{Hold, Tools};
use uncut_media::{BackwardsCopy, Cancel, CopyFile, Drawer, Makers};
use uncut_model::Project;
use uncut_protocol::{ExportJob, ProxyState};

use self::runs::{Asker, Runs};
pub(crate) use self::runs::{NoCopy, Pins};
use self::small::{Small, Weights};
use self::table::{Copy, Line};
#[cfg(target_os = "macos")]
pub(crate) use self::worker::run_as_copy_worker;
use crate::exports::is_busy;
use crate::service::{Hub, Order, Shown};

/// How often clients hear how far a copy is.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// A copy is done only once it has its name.
const ALMOST_DONE: f64 = 0.99;

/// Makes one copy and tells how much of it is done.
type Make<C> = fn(&Copies, &C, &Cancel, &mut dyn FnMut(f64)) -> Result<(), NoCopy>;

pub(crate) struct Copies {
    pub states: Arc<Hub<Vec<ProxyState>>>,
    tools: Tools,
    drawer: Option<Drawer>,
    shown: Arc<Shown>,
    makes_small: bool,
    weights: Weights,
    runs: Arc<Runs>,
    table: Mutex<Table>,
    /// Something may begin, or everything ends.
    changed: Condvar,
    /// Asks to look at the project and its files again.
    look: Arc<Notify>,
    /// Stops the small copy that is being made for as long as something else goes first.
    small_waits: Hold,
}

#[derive(Default)]
struct Table {
    small: Line<Small>,
    backwards: Line<BackwardsCopy>,
    is_exporting: bool,
    is_playing: bool,
    is_closed: bool,
}

/// What the copies are started with.
pub(crate) struct Start<'a> {
    pub tools: Tools,
    /// One that calls `run_as_export_worker` first.
    pub worker: PathBuf,
    pub shown: Arc<Shown>,
    pub order: &'a Arc<Order>,
    /// Backwards copies are always made: reversed clips can't be played without.
    pub makes_small: bool,
}

impl Copies {
    pub fn start(start: Start) -> io::Result<(Arc<Self>, Vec<JoinHandle<()>>)> {
        let copies = Arc::new(Self {
            states: Hub::new(start.order, Vec::new()),
            runs: Runs::new(start.tools.clone()),
            tools: start.tools,
            drawer: drawer(start.worker),
            shown: start.shown,
            makes_small: start.makes_small,
            weights: Weights::default(),
            table: Mutex::default(),
            changed: Condvar::new(),
            look: Arc::default(),
            small_waits: Hold::default(),
        });
        let small = copies.spawn("uncut-small-copies", |copies| {
            copies.work(|table| &mut table.small, Self::make_small);
        })?;
        let backwards = copies.spawn("uncut-backwards-copies", |copies| {
            copies.work(|table| &mut table.backwards, Self::make_backwards);
        })?;
        Ok((copies, vec![small, backwards]))
    }

    fn spawn(
        self: &Arc<Self>,
        name: &str,
        work: impl FnOnce(&Self) + Send + 'static,
    ) -> io::Result<JoinHandle<()>> {
        let copies = Arc::clone(self);
        let thread = thread::Builder::new().name(name.into());
        thread.spawn(move || work(&copies))
    }

    /// Looks at the project after every change, and at the exports.
    pub fn follow(self: &Arc<Self>, exports: &Arc<Hub<Vec<ExportJob>>>, on: &Handle) {
        let projects = self.shown.snapshots.listen(Arc::clone(&self.look));
        let (copies, look) = (Arc::downgrade(self), Arc::clone(&self.look));
        on.spawn(async move {
            loop {
                look.notified().await;
                projects.newest();
                if !look_again(&copies).await {
                    return;
                }
            }
        });
        let wake = Arc::<Notify>::default();
        let jobs = exports.listen(Arc::clone(&wake));
        let copies = Arc::downgrade(self);
        on.spawn(async move {
            loop {
                wake.notified().await;
                let Some(copies) = copies.upgrade() else {
                    return;
                };
                if let Some(jobs) = jobs.newest() {
                    copies.change(|table| table.is_exporting = is_busy(&jobs));
                }
            }
        });
    }

    /// Makes what runs stand still while playback needs the computer.
    pub fn hold_for_playback(&self, is_held: bool) {
        self.change(|table| table.is_playing = is_held);
    }

    pub fn stop(&self) {
        self.change(|table| {
            table.is_closed = true;
            table.small.stop();
            table.backwards.stop();
        });
        self.runs.close();
    }

    /// The small copy of a media, once it is there for the file as it is now.
    pub fn small(&self, media: &str) -> Option<PathBuf> {
        let known = {
            let table = self.table();
            let mut finished = table.small.finished();
            finished.find(|small| small.media_id == media).cloned()
        };
        let known = known?;
        let found = known.find();
        if found.is_none() {
            self.look.notify_one();
        }
        found
    }

    /// The backwards copy of a part of a media, once it is there for the file as it is now.
    pub fn backwards(&self, media: &str, part: ReversedRange) -> Option<PathBuf> {
        let known = {
            let table = self.table();
            let mut copies = table.backwards.copies();
            let is_asked = |copy: &&Arc<BackwardsCopy>| {
                copy.media_id == media && (copy.from as f64, copy.to as f64) == (part.from, part.to)
            };
            copies.find(is_asked).cloned()
        };
        let known = known?;
        if uncut_media::file_key(&known.path).ok().as_ref() != Some(&known.key) {
            self.look.notify_one();
            return None;
        }
        known.find()
    }

    /// Makes the backwards copies that a project reads and that aren't there yet, whatever else
    /// runs, and tells which of how many comes next. They stay while the answer is kept. Blocks.
    pub fn ready_backwards(
        &self,
        folder: &Path,
        project: &Arc<Project>,
        cancel: &Cancel,
        on_next: &mut dyn FnMut(usize, usize),
    ) -> Result<Pins, NoCopy> {
        let copies = backwards::copies_of(folder, project);
        let pins = self.runs.pin(&copies);
        for (index, copy) in copies.iter().enumerate() {
            on_next(index, copies.len());
            self.runs
                .make(copy, Asker::Export, cancel, &mut |_, _| {})?;
        }
        Ok(pins)
    }

    /// Reads the files' headers, so it may take a moment. Called by one at a time.
    fn look_at_project(&self) {
        let open = self.shown.project();
        let (mut small, mut backwards) = (Vec::new(), Vec::new());
        if let Some(open) = &open {
            backwards = backwards::needed(&open.folder, &open.project);
            backwards::sweep(&open.folder, &backwards, &self.runs);
            if self.makes_small {
                small = self.weights.needed(&self.tools, open);
                small::sweep(open, &small);
            }
        }
        self.change(|table| {
            table.small.replace(small);
            table.backwards.replace(backwards);
        });
    }

    /// Makes one copy after another until the service ends.
    fn work<C: Copy>(&self, line: fn(&mut Table) -> &mut Line<C>, make: Make<C>) {
        while let Some((copy, cancel)) = self.next(line) {
            let mut last: Option<Instant> = None;
            let mut on_progress = |share: f64| {
                if last.is_none_or(|last| last.elapsed() >= PROGRESS_EVERY) {
                    last = Some(Instant::now());
                    self.change(|table| line(table).tell(&copy, share.min(ALMOST_DONE)));
                }
            };
            let made = make(self, &copy, &cancel, &mut on_progress);
            let has_failed = matches!(made, Err(NoCopy::Failed(_)));
            self.change(|table| line(table).finish(&copy, made));
            if has_failed {
                self.look.notify_one();
            }
        }
    }

    fn next<C: Copy>(&self, line: fn(&mut Table) -> &mut Line<C>) -> Option<(Arc<C>, Cancel)> {
        let mut table = self.table();
        loop {
            if table.is_closed {
                return None;
            }
            if table.lets_begin(C::GOES_LAST)
                && let Some(begun) = line(&mut table).begin()
            {
                self.publish(&table);
                return Some(begun);
            }
            let changed = self.changed.wait(table);
            table = changed.unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn make_small(
        &self,
        copy: &Small,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<(), NoCopy> {
        let makers = Makers {
            tools: &self.tools,
            drawer: self.drawer.as_ref(),
        };
        copy.make(&makers, cancel, &self.small_waits, on_progress)
    }

    fn make_backwards(
        &self,
        copy: &BackwardsCopy,
        cancel: &Cancel,
        on_progress: &mut dyn FnMut(f64),
    ) -> Result<(), NoCopy> {
        let mut on_step = |done: usize, all: usize| on_progress(done as f64 / all.max(1) as f64);
        let made = self.runs.make(copy, Asker::Preview, cancel, &mut on_step);
        made.map(drop)
    }

    fn change(&self, change: impl FnOnce(&mut Table)) {
        let mut table = self.table();
        change(&mut table);
        self.publish(&table);
        self.changed.notify_all();
    }

    /// Clients hear only of what is new.
    fn publish(&self, table: &Table) {
        self.runs.hold(!table.lets_begin(false));
        self.small_waits.set(!table.lets_begin(true));
        let small = table.small.states(table.is_exporting);
        let states: Vec<_> = small
            .chain(table.backwards.states(table.is_exporting))
            .collect();
        if states != self.states.now() {
            self.states.set(states);
        }
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Table {
    /// One heavy job at a time: exports, playback, backwards copies and then the small ones.
    fn lets_begin(&self, goes_last: bool) -> bool {
        let is_needed_elsewhere = self.is_exporting || self.is_playing;
        !is_needed_elsewhere && !(goes_last && self.backwards.is_busy())
    }
}

#[cfg(target_os = "macos")]
fn drawer(program: PathBuf) -> Option<Drawer> {
    let argument = worker::ARGUMENT;
    Some(Drawer { program, argument })
}

#[cfg(not(target_os = "macos"))]
fn drawer(_: PathBuf) -> Option<Drawer> {
    None
}

/// False once the service has ended.
async fn look_again(copies: &Weak<Copies>) -> bool {
    let Some(copies) = copies.upgrade() else {
        return false;
    };
    let looking = tokio::task::spawn_blocking(move || copies.look_at_project());
    looking.await.is_ok()
}

fn remove(file: &CopyFile) {
    if let Err(error) = file.remove() {
        tracing::warn!("a copy that nobody needs stays: {error}");
    }
}

#[cfg(test)]
mod tests {
    use uncut_media::BackwardsSource;

    use super::table::Needed;
    use super::*;

    fn backwards_copy() -> Needed<BackwardsCopy> {
        Needed {
            copy: BackwardsCopy {
                project: "/p".into(),
                media_id: "m".into(),
                path: "/p/a.mp4".into(),
                key: "0123456789ab".into(),
                from: 0,
                to: 30,
                fps: 30.0,
                source: BackwardsSource::default(),
            },
            is_there: false,
        }
    }

    #[test]
    fn exports_playback_and_backwards_copies_go_first() {
        let begins = |table: &Table| (table.lets_begin(false), table.lets_begin(true));
        let mut table = Table::default();
        assert_eq!(begins(&table), (true, true));
        table.is_exporting = true;
        assert_eq!(begins(&table), (false, false));
        table.is_exporting = false;
        table.is_playing = true;
        assert_eq!(begins(&table), (false, false));
        table.is_playing = false;
        table.backwards.replace(vec![backwards_copy()]);
        assert_eq!(begins(&table), (true, false));
        let (copy, _) = table.backwards.begin().unwrap();
        assert_eq!(begins(&table), (true, false));
        table.backwards.finish(&copy, Ok(()));
        assert_eq!(begins(&table), (true, true));
    }
}
