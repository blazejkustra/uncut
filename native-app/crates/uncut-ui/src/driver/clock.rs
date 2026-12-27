//! What a person waits for, timed in the app itself: a project that opens, an edit that shows, and
//! one request to the service.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::AsyncApp;
use serde::Deserialize;
use serde_json::{Value, json};
use uncut_protocol::{
    Client, ExportStart, HistoryJump, MediaImport, Method, ProjectEdit, ProjectGet, ProjectRedo,
    ProjectUndo, call,
};

use super::{Driven, Held, LONGEST_WAIT, Reply, Shown};
use crate::shell::Shell;

/// How often the clock looks whether it is done.
const LOOK: Duration = Duration::from_millis(1);
/// How often a playing window is drawn while the display is off: as often as its time changes.
const DARK_FRAME: Duration = Duration::from_millis(100);
const LONGEST_PLAY: Duration = Duration::from_secs(600);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Timed {
    /// From the press on a recent project to its first picture.
    Open { dir: String },
    /// From the press of a key to the timeline with another number of clips.
    Key {
        code: u16,
        #[serde(default)]
        held: Held,
    },
    /// From the press of Space until the playhead moves.
    Play,
}

/// What the window shows of the project.
#[derive(PartialEq)]
struct Seen {
    dir: Option<String>,
    clips: usize,
    pictures: u64,
    frame: f64,
}

const SPACE: u16 = 49;

fn seen(shell: &Shell, cx: &gpui::App) -> Seen {
    let models = &shell.models;
    let session = models.session.read(cx);
    let board = session.board();
    Seen {
        dir: session.open().map(|open| open.snapshot.dir.clone()),
        clips: board.map_or(0, |board| board.clips().count()),
        pictures: models.transport.read(cx).player().stats().drawn,
        frame: models.transport.read(cx).player().position().frame,
    }
}

impl Driven {
    fn seen(&self, cx: &mut AsyncApp) -> Result<Seen, String> {
        self.see(cx, |shown, _, cx| match shown {
            Shown::Project(shell) => Ok(seen(shell.read(cx), cx)),
            Shown::Settings(_) | Shown::Recorder(_) => {
                Err("This window has no project".to_string())
            }
        })?
    }

    pub async fn time(&self, what: Timed, cx: &mut AsyncApp) -> Reply {
        let before = self.seen(cx)?;
        let start = Instant::now();
        let is_done: Box<dyn Fn(&Seen) -> bool> = match what {
            Timed::Open { dir } => {
                self.open(&dir, cx)?;
                let pictures = before.pictures;
                Box::new(move |now| {
                    now.dir.as_deref() == Some(dir.as_str()) && now.pictures > pictures
                })
            }
            Timed::Key { code, held } => {
                self.hands.key(code, held);
                Box::new(move |now| now.clips != before.clips)
            }
            Timed::Play => {
                self.hands.key(SPACE, Held::default());
                Box::new(move |now| now.frame > before.frame)
            }
        };
        loop {
            let is_shown = is_done(&self.seen(cx)?);
            if self.is_dirty(cx) {
                self.host.draw_now(self.view);
            }
            if is_shown {
                return Ok(json!({ "ms": start.elapsed().as_secs_f64() * 1000.0 }));
            }
            if start.elapsed() > LONGEST_WAIT {
                return Err("It never showed".into());
            }
            cx.background_executor().timer(LOOK).await;
        }
    }

    fn open(&self, dir: &str, cx: &mut AsyncApp) -> Result<(), String> {
        self.see(cx, |shown, window, cx| {
            if let Shown::Project(shell) = shown {
                let session = shell.read(cx).models.session.clone();
                session.update(cx, |session, cx| {
                    session.open_at(dir.to_string(), window, cx);
                });
            }
        })
    }

    /// Follows the playback to its end, and draws the window when the display doesn't ask for it.
    pub async fn watch_play(&self, cx: &mut AsyncApp) -> Reply {
        let is_dark = !self.hands.screen_is_on();
        let before = self.see(cx, |shown, _, cx| shown.draws(cx))?;
        let start = Instant::now();
        while self.is_playing(cx)? && start.elapsed() < LONGEST_PLAY {
            cx.background_executor().timer(DARK_FRAME).await;
            if is_dark && self.is_dirty(cx) {
                self.host.draw_now(self.view);
            }
        }
        Ok(json!({
            "seconds": start.elapsed().as_secs_f64(),
            "drawnInTheDark": is_dark,
            "before": before,
            "after": self.see(cx, |shown, _, cx| shown.draws(cx))?,
        }))
    }

    fn is_playing(&self, cx: &mut AsyncApp) -> Result<bool, String> {
        self.see(cx, |shown, _, cx| match shown {
            Shown::Project(shell) => shell.read(cx).models.transport.read(cx).is_playing(),
            Shown::Settings(_) | Shown::Recorder(_) => false,
        })
    }

    pub async fn call(&self, method: &str, payload: Value, cx: &mut AsyncApp) -> Reply {
        let client = self.see(cx, |shown, _, cx| match shown {
            Shown::Project(shell) => Some(shell.read(cx).models.session.read(cx).client.clone()),
            Shown::Settings(_) | Shown::Recorder(_) => None,
        })?;
        let client = client.ok_or("This window has no project")?;
        // On the main thread the answer would wait for the window to draw what it changed.
        let asked = ask_by_name(client, method.to_string(), payload);
        cx.background_executor().spawn(asked).await
    }
}

async fn ask_by_name(client: Arc<dyn Client>, method: String, payload: Value) -> Reply {
    match method.as_str() {
        ProjectEdit::NAME => ask::<ProjectEdit>(&client, payload).await,
        ProjectUndo::NAME => ask::<ProjectUndo>(&client, payload).await,
        ProjectRedo::NAME => ask::<ProjectRedo>(&client, payload).await,
        ProjectGet::NAME => ask::<ProjectGet>(&client, payload).await,
        HistoryJump::NAME => ask::<HistoryJump>(&client, payload).await,
        MediaImport::NAME => ask::<MediaImport>(&client, payload).await,
        ExportStart::NAME => ask::<ExportStart>(&client, payload).await,
        _ => Err(format!("The driver can't call {method}")),
    }
}

async fn ask<M: Method>(client: &Arc<dyn Client>, payload: Value) -> Reply {
    let input = serde_json::from_value(payload).map_err(|error| error.to_string())?;
    let start = Instant::now();
    let answer = call::<M>(client, input).await;
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    let answer = answer.map_err(|refusal| format!("{}: {}", refusal.reason, refusal.message))?;
    let answer = serde_json::to_value(answer).map_err(|error| error.to_string())?;
    Ok(json!({ "ms": ms, "answer": answer }))
}
