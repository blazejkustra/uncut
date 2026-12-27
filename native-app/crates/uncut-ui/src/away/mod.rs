//! A window whose projects are on another computer: the connection, files on their way there and
//! back, and the folders there in place of the Mac's own dialogs.

mod browser;
mod moves;
mod strip;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    App, AppContext as _, ClipboardItem, Context, Entity, EventEmitter, ExternalPaths, Global,
    PathPromptOptions, Task, Window, WindowId,
};
use tokio::sync::{mpsc, oneshot};
use uncut_media::Cancel;
use uncut_protocol::Client;

use self::moves::Moves;
pub use self::moves::Step;
pub use self::strip::{strip, switcher};
use crate::parts::{Popups, Toast};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Connecting,
    Connected,
    /// It comes back by itself. With why it is gone.
    Lost(String),
}

/// Another computer that a window works on. Calls return at once, and what they tell comes from
/// any thread.
pub trait Elsewhere: Send + Sync {
    fn name(&self) -> String;
    /// Tells how the connection is now, and every change.
    fn watch(&self, tell: Box<dyn Fn(Line) + Send + Sync>);
    /// Puts a file of this Mac into the project that is open there.
    fn upload(&self, file: &Path, cancel: Cancel, tell: Box<dyn Fn(Step) + Send>);
    /// Brings the video of a finished export here.
    fn download(&self, job: &str, to: &Path, cancel: Cancel, tell: Box<dyn Fn(Step) + Send>);
}

pub struct Away {
    place: Arc<dyn Elsewhere>,
    client: Arc<dyn Client>,
    name: String,
    line: Line,
    was_connected: bool,
    /// Files go into an open project.
    pub has_project: bool,
    moves: Moves,
}

/// The connection is there, for the first time or again.
pub struct Arrived;

impl EventEmitter<Arrived> for Away {}

#[derive(Default)]
struct Windows(HashMap<WindowId, Entity<Away>>);

impl Global for Windows {}

/// What a window works on, unless that is this Mac.
pub fn of(window: &Window, cx: &App) -> Option<Entity<Away>> {
    let id = window.window_handle().window_id();
    cx.try_global::<Windows>()?.0.get(&id).cloned()
}

impl Away {
    pub fn install(
        place: Arc<dyn Elsewhere>,
        client: Arc<dyn Client>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let id = window.window_handle().window_id();
        let away = cx.new(|cx| Self::new(place, client, window, cx));
        cx.default_global::<Windows>().0.insert(id, away.clone());
        cx.observe_release(&away, move |_, cx| {
            cx.default_global::<Windows>().0.remove(&id);
        })
        .detach();
        away
    }

    fn new(
        place: Arc<dyn Elsewhere>,
        client: Arc<dyn Client>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (send, mut receive) = mpsc::unbounded_channel();
        place.watch(Box::new(move |line| {
            send.send(line).ok();
        }));
        cx.spawn_in(window, async move |this, cx| {
            while let Some(line) = receive.recv().await {
                let taken = this.update_in(cx, |this, window, cx| this.take(line, window, cx));
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            name: place.name(),
            place,
            client,
            line: Line::Connecting,
            was_connected: false,
            has_project: false,
            moves: Moves::default(),
        }
    }

    fn take(&mut self, line: Line, window: &mut Window, cx: &mut Context<Self>) {
        if self.line == line {
            return;
        }
        if line == Line::Connected {
            if self.was_connected {
                let text = format!("Connected to {} again", self.name);
                window.defer(cx, move |window, cx| {
                    Popups::toast(Toast::new(text).of_window(), window, cx);
                });
            }
            self.was_connected = true;
            cx.emit(Arrived);
        }
        self.line = line;
        cx.notify();
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn line(&self) -> &Line {
        &self.line
    }
}

/// Asks for files or folders of the computer that the window works on.
pub fn choose(
    options: PathPromptOptions,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<Vec<PathBuf>>> {
    let Some(away) = of(window, cx) else {
        let chosen = cx.prompt_for_paths(options);
        return cx
            .foreground_executor()
            .spawn(async move { chosen.await.ok()?.ok()? });
    };
    let (answer, answered) = oneshot::channel();
    browser::open(&away, options, answer, window, cx);
    cx.foreground_executor()
        .spawn(async move { answered.await.ok() })
}

/// Goes on with files of this Mac where the window works: at once on this Mac, else when they are
/// there.
pub fn bring(
    files: Vec<PathBuf>,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(Vec<PathBuf>, &mut Window, &mut App) + 'static,
) {
    let Some(away) = of(window, cx) else {
        then(files, window, cx);
        return;
    };
    let brought = away.update(cx, |away, cx| away.upload(files, window, cx));
    window
        .spawn(cx, async move |cx| {
            let there = brought.await;
            if !there.is_empty() {
                cx.update(|window, cx| then(there, window, cx)).ok();
            }
        })
        .detach();
}

/// Footage dropped before there is a project. It can only go into one, so elsewhere it has to wait.
pub fn bring_footage(
    paths: &ExternalPaths,
    window: &mut Window,
    cx: &mut App,
    then: impl FnOnce(&ExternalPaths, &mut Window, &mut App),
) {
    let Some(away) = of(window, cx) else {
        then(paths, window, cx);
        return;
    };
    let name = &away.read(cx).name;
    let text =
        format!("Make the project first, then drop the files on it to upload them to {name}.");
    Popups::toast(Toast::error(text), window, cx);
}

/// Shows a file in the Finder, or says where it is when that is elsewhere.
pub fn reveal(path: &Path, window: &mut Window, cx: &mut App) {
    let Some(away) = of(window, cx) else {
        cx.reveal_path(path);
        return;
    };
    let path = path.display().to_string();
    let text = format!("It is on {}: {path}", away.read(cx).name);
    let copy = Rc::new(move |_: &mut Window, cx: &mut App| {
        cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
    });
    Popups::toast(Toast::new(text).action("Copy path", copy), window, cx);
}
