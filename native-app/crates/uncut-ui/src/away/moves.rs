//! Files on their way between this Mac and the other computer.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{App, Context, Task, Window};
use tokio::sync::mpsc::unbounded_channel;
use uncut_media::Cancel;

use super::Away;
use crate::parts::{Popups, Toast};

/// How far a file is.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// 0 to 1.
    Part(f64),
    /// With its place there.
    Done(String),
    Failed(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    There,
    Here,
}

pub struct Move {
    pub id: usize,
    pub name: String,
    pub way: Way,
    pub part: f64,
    /// The export that is being fetched.
    job: Option<String>,
    cancel: Cancel,
}

#[derive(Default)]
pub struct Moves {
    pub all: Vec<Move>,
    count: usize,
}

type Begin = Box<dyn FnOnce(Cancel, Box<dyn Fn(Step) + Send>)>;

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

impl Away {
    /// One after another. What couldn't be brought is said, and is missing in the answer.
    pub fn upload(
        &mut self,
        files: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Vec<PathBuf>> {
        let (folders, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|it| it.is_dir());
        if let Some(folder) = folders.first() {
            let text = format!(
                "{} is a folder. Drop the files in it to upload them to {}.",
                name_of(folder),
                self.name
            );
            say(Toast::error(text), window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            let mut there = Vec::new();
            for file in files {
                let moved =
                    this.update_in(cx, |this, window, cx| this.upload_one(file, window, cx));
                let Ok(moved) = moved else { break };
                there.extend(moved.await.map(PathBuf::from));
            }
            there
        })
    }

    fn upload_one(
        &mut self,
        file: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<String>> {
        let place = Arc::clone(&self.place);
        let name = name_of(&file);
        let begin: Begin = Box::new(move |cancel, tell| place.upload(&file, cancel, tell));
        self.follow(name, Way::There, None, begin, window, cx)
    }

    pub fn is_fetching(&self, job: &str) -> bool {
        let mut moves = self.moves.all.iter();
        moves.any(|it| it.job.as_deref() == Some(job))
    }

    /// Asks where the video of an export goes on this Mac, and brings it.
    pub fn download(&self, job: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let folder = std::env::home_dir().unwrap_or_default().join("Downloads");
        let job = job.to_string();
        #[cfg(feature = "driver")]
        if let Some(folder) = std::env::var_os("UNCUT_DOWNLOADS") {
            let to = PathBuf::from(folder).join(name);
            cx.spawn_in(window, async move |this, cx| {
                this.update_in(cx, |this, window, cx| {
                    this.fetch(job, to, window, cx).detach()
                })
                .ok();
            })
            .detach();
            return;
        }
        let asked = cx.prompt_for_new_path(&folder, Some(name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(to))) = asked.await else {
                return;
            };
            let fetched = this.update_in(cx, |this, window, cx| this.fetch(job, to, window, cx));
            if let Ok(fetched) = fetched {
                fetched.await;
            }
        })
        .detach();
    }

    pub fn fetch(
        &mut self,
        job: String,
        to: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let place = Arc::clone(&self.place);
        let (name, wanted, target) = (name_of(&to), job.clone(), to.clone());
        let begin: Begin =
            Box::new(move |cancel, tell| place.download(&wanted, &target, cancel, tell));
        let fetched = self.follow(name.clone(), Way::Here, Some(job), begin, window, cx);
        cx.spawn_in(window, async move |_, cx| {
            if fetched.await.is_none() {
                return;
            }
            let show = Rc::new(move |_: &mut Window, cx: &mut App| cx.reveal_path(&to));
            let toast = Toast::new(format!("{name} is on this Mac")).action("Show in Finder", show);
            let toast = toast.of_window();
            cx.update(|window, cx| Popups::toast(toast, window, cx))
                .ok();
        })
    }

    /// The place of the file when it has arrived.
    fn follow(
        &mut self,
        name: String,
        way: Way,
        job: Option<String>,
        begin: Begin,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Option<String>> {
        let (tell, mut news) = unbounded_channel();
        let cancel = Cancel::default();
        self.moves.count += 1;
        let id = self.moves.count;
        self.moves.all.push(Move {
            id,
            name: name.clone(),
            way,
            part: 0.0,
            job,
            cancel: cancel.clone(),
        });
        begin(
            cancel.clone(),
            Box::new(move |step| {
                tell.send(step).ok();
            }),
        );
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let mut end = None;
            while let Some(step) = news.recv().await {
                let Step::Part(part) = step else {
                    end = Some(step);
                    break;
                };
                this.update(cx, |this, cx| this.set_part(id, part, cx))
                    .ok()?;
            }
            this.update_in(cx, |this, window, cx| {
                this.moves.all.retain(|it| it.id != id);
                cx.notify();
                match end {
                    Some(Step::Done(place)) => Some(place),
                    _ if cancel.is_cancelled() => None,
                    Some(Step::Failed(why)) => {
                        say(Toast::error(this.failed(&name, way, &why)), window, cx);
                        None
                    }
                    _ => None,
                }
            })
            .ok()?
        })
    }

    fn failed(&self, name: &str, way: Way, why: &str) -> String {
        match way {
            Way::There => format!("{name} didn't get to {}. {why}", self.name),
            Way::Here => format!("{name} didn't get here from {}. {why}", self.name),
        }
    }

    fn set_part(&mut self, id: usize, part: f64, cx: &mut Context<Self>) {
        if let Some(moving) = self.moves.all.iter_mut().find(|it| it.id == id) {
            moving.part = part;
            cx.notify();
        }
    }

    pub(super) fn moves(&self) -> &[Move] {
        &self.moves.all
    }

    pub(super) fn cancel(&self, id: usize) {
        if let Some(moving) = self.moves.all.iter().find(|it| it.id == id) {
            moving.cancel.cancel();
        }
    }
}

fn say(toast: Toast, window: &mut Window, cx: &mut Context<Away>) {
    window.defer(cx, move |window, cx| {
        Popups::toast(toast.of_window(), window, cx);
    });
}
