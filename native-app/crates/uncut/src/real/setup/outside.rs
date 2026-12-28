//! Agents from outside Uncut: whether they are let in, and which window answers them.

use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;
use tokio::time::{Instant, sleep};
use uncut_media::trouble;
use uncut_server::outside::{
    Forward, Gateway, ROUTE, folder_asked_for, not_open_here, port, project_asked_for, refusal,
    tool_answer,
};
use uncut_ui::routing::Wish;
use uncut_ui::setup::{OutsideAgents, Problem};

use super::Mac;
use crate::real::Running;

const TIME_TO_OPEN: Duration = Duration::from_secs(15);
const LOOKS_AGAIN_AFTER: Duration = Duration::from_millis(200);
const NO_WINDOW: &str = "No Uncut window is open. Open one from the Dock, then try again.";

fn why_closed(error: &io::Error) -> String {
    match error.kind() {
        ErrorKind::AddrInUse => format!(
            "Port {} is taken by another program, so outside agents can't connect. Quit it, then turn this off and on again.",
            port()
        ),
        _ => format!("Outside agents can't connect: {}.", trouble::reason(error)),
    }
}

impl Mac {
    /// As it was left.
    pub(super) fn open_door_again(&self) {
        if self.0.door.is_open() {
            self.open_door();
        } else {
            self.show_door(None);
        }
    }

    pub(super) fn let_in(&self, lets_in: bool) {
        if let Err(error) = self.0.door.set_open(lets_in) {
            let problem = format!("This can't be saved: {}.", trouble::reason(&error));
            return self.change(|state| state.problem = Some(Problem::new(problem)));
        }
        if lets_in {
            return self.open_door();
        }
        self.close_door();
        self.show_door(None);
    }

    pub(super) fn renew_token(&self) {
        let renewed = self.0.door.new_token();
        if let Err(error) = &renewed {
            let problem = format!("There is no new token: {}.", trouble::reason(error));
            self.change(|state| state.problem = Some(Problem::new(problem)));
        } else if self.0.door.is_open() {
            self.open_door();
        }
    }

    fn close_door(&self) {
        drop(self.gateway().take());
    }

    /// Also with another token than before.
    fn open_door(&self) {
        self.close_door();
        let mac = self.clone();
        self.0.runtime.spawn(async move {
            let opened = match mac.0.door.token() {
                Ok(token) => Gateway::open(port(), token, mac.forward()).await,
                Err(error) => Err(error),
            };
            let problem = opened.as_ref().err().map(why_closed);
            if let Err(error) = &opened {
                tracing::warn!("outside agents can't connect: {error}");
            }
            *mac.gateway() = opened.ok();
            mac.show_door(problem);
        });
    }

    /// The token is made the first time somebody lets them in.
    fn show_door(&self, problem: Option<String>) {
        let are_let_in = self.0.door.is_open();
        let port = self.gateway().as_ref().map_or_else(port, Gateway::port);
        let token = are_let_in.then(|| self.0.door.token().ok()).flatten();
        self.change(|state| {
            state.problem = problem.map(Problem::new);
            state.outside = Some(OutsideAgents {
                are_let_in,
                url: format!("http://127.0.0.1:{port}{ROUTE}"),
                token: token.unwrap_or_default(),
            });
        });
    }

    fn forward(&self) -> Forward {
        let mac = Arc::downgrade(&self.0);
        Arc::new(move |message| {
            let mac = mac.upgrade().map(Self);
            Box::pin(async move { mac?.route(message).await })
        })
    }

    async fn route(&self, message: Value) -> Option<Value> {
        let id = message["id"].clone();
        if let Some(folder) = folder_asked_for(&message) {
            return match self.window_with(&folder) {
                Some(window) => window.answer_outside(message).await,
                None => Some(not_open_here(&message)),
            };
        }
        let Some(path) = project_asked_for(&message) else {
            let window = self.window_at_work();
            return match window {
                Some(window) => window.answer_outside(message).await,
                None => Some(refusal(&id, NO_WINDOW)),
            };
        };
        if let Some(server) = self.0.windows.name_in_use() {
            let why = format!(
                "Uncut works on {server} now, and this opens what is on the user's Mac. Ask them to choose This Mac in Settings, Environments."
            );
            return Some(tool_answer(&id, &why, true));
        }
        if path
            .extension()
            .is_some_and(|it| it.eq_ignore_ascii_case("uncut"))
        {
            return Some(self.open_project(&id, &path).await);
        }
        self.open_footage(message).await
    }

    /// The one in front with a project, else one behind it, else any.
    fn window_at_work(&self) -> Option<Arc<Running>> {
        let windows = self.0.windows.here();
        let with_project = windows.iter().rfind(|it| it.open_folder().is_some());
        with_project.or(windows.last()).cloned()
    }

    fn window_with(&self, folder: &Path) -> Option<Arc<Running>> {
        let mut windows = self.0.windows.here().into_iter();
        windows.find(|it| it.open_folder().as_deref() == Some(folder))
    }

    async fn open_project(&self, id: &Value, path: &Path) -> Value {
        let folder = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let shown = folder.display();
        self.0
            .windows
            .wish(Wish::Open(folder.display().to_string()));
        match in_time(|| self.window_with(&folder)).await {
            Some(_) => tool_answer(id, &format!("Project opened at {shown}."), false),
            None => {
                let why = format!(
                    "Uncut couldn't open {shown} in time. Check that it's an Uncut project."
                );
                tool_answer(id, &why, true)
            }
        }
    }

    /// In a window without a project, which comes to the front with the new one.
    async fn open_footage(&self, message: Value) -> Option<Value> {
        let empty = || {
            let windows = self.0.windows.here();
            windows.into_iter().rfind(|it| it.open_folder().is_none())
        };
        if empty().is_none() {
            self.0.windows.wish(Wish::Window);
        }
        let Some(window) = in_time(empty).await else {
            return Some(refusal(&message["id"], NO_WINDOW));
        };
        let answer = window.answer_outside(message).await;
        if let Some(folder) = window.open_folder() {
            self.0
                .windows
                .wish(Wish::Open(folder.display().to_string()));
        }
        answer
    }
}

async fn in_time<T>(look: impl Fn() -> Option<T>) -> Option<T> {
    let end = Instant::now() + TIME_TO_OPEN;
    loop {
        let found = look();
        if found.is_some() || Instant::now() > end {
            return found;
        }
        sleep(LOOKS_AGAIN_AFTER).await;
    }
}
