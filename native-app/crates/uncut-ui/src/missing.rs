//! Files of the open project that aren't where it says, and how they are found again.

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, Context, Entity, SharedString, Task, Window};
use uncut_model::Id;
use uncut_protocol::{
    MediaMissing, MediaRelink, MissingMedia, Nothing, Relink, Relinked, WrongFile, call,
};

use crate::exports::file_name;
use crate::parts::{Popups, Toast};
use crate::session::{Edited, Session, Switched};
use crate::shell::find_missing;
use crate::transport::Transport;

const CAUSE: &str = "missing files";

/// A drive that was away may come back.
const LOOK_AGAIN: Duration = Duration::from_secs(4);

pub struct Missing {
    session: Entity<Session>,
    transport: Entity<Transport>,
    gone: Vec<MissingMedia>,
    /// The media that were looked for, with their paths.
    known: Vec<(Id, String)>,
    /// What came of the last search.
    pub note: Option<SharedString>,
    pub wrong: Vec<WrongFile>,
    is_searching: bool,
    has_told: bool,
    looking: Option<Task<()>>,
}

pub fn count_words(count: usize) -> String {
    match count {
        1 => "1 file is missing".to_string(),
        count => format!("{count} files are missing"),
    }
}

impl Missing {
    pub fn new(
        session: &Entity<Session>,
        transport: &Entity<Transport>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.subscribe_in(session, window, |this, _, _: &Switched, window, cx| {
            this.start_over(window, cx);
        })
        .detach();
        cx.subscribe_in(session, window, |this, _, _: &Edited, window, cx| {
            if this.has_other_files(cx) {
                let transport = this.transport.clone();
                transport.update(cx, |transport, cx| transport.forget_troubles(cx));
                this.look(window, cx);
            }
        })
        .detach();
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.look(window, cx);
            }
        })
        .detach();
        Self {
            session: session.clone(),
            transport: transport.clone(),
            gone: Vec::new(),
            known: Vec::new(),
            note: None,
            wrong: Vec::new(),
            is_searching: false,
            has_told: false,
            looking: None,
        }
    }

    pub fn gone(&self) -> &[MissingMedia] {
        &self.gone
    }

    pub fn is_gone(&self, media: &str) -> bool {
        self.gone.iter().any(|gone| gone.id == media)
    }

    pub fn is_searching(&self) -> bool {
        self.is_searching
    }

    fn start_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.gone.clear();
        self.known.clear();
        self.forget_search();
        self.has_told = false;
        self.looking = None;
        self.look(window, cx);
        cx.notify();
    }

    pub fn forget_search(&mut self) {
        self.note = None;
        self.wrong.clear();
    }

    fn files(&self, cx: &App) -> Vec<(Id, String)> {
        let open = self.session.read(cx).open();
        let media = open
            .into_iter()
            .flat_map(|open| &open.snapshot.project.media);
        let files = media.map(|media| (media.id.clone(), media.path.clone()));
        files.collect()
    }

    fn has_other_files(&self, cx: &App) -> bool {
        self.files(cx) != self.known
    }

    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.known = self.files(cx);
        if self.known.is_empty() {
            self.looking = None;
            self.take(Vec::new(), window, cx);
            return;
        }
        let client = self.session.read(cx).client.clone();
        self.looking = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(gone) = call::<MediaMissing>(&client, Nothing {}).await else {
                    return;
                };
                let is_whole = gone.is_empty();
                let taken = this.update_in(cx, |this, window, cx| this.take(gone, window, cx));
                if is_whole || taken.is_err() {
                    return;
                }
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
        }));
    }

    fn take(&mut self, gone: Vec<MissingMedia>, window: &mut Window, cx: &mut Context<Self>) {
        if self.gone == gone {
            return;
        }
        let came_back = self.gone.iter().any(|it| !gone.contains(it));
        self.gone = gone;
        if came_back {
            self.transport
                .update(cx, |transport, cx| transport.forget_troubles(cx));
        }
        if self.gone.is_empty() {
            window.defer(cx, |window, cx| Popups::settle(CAUSE, window, cx));
        } else if !self.has_told {
            self.has_told = true;
            self.tell(window, cx);
        }
        cx.notify();
    }

    fn tell(&self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        let find = Rc::new(move |window: &mut Window, cx: &mut App| {
            find_missing(&this, window, cx);
        });
        let toast = Toast::new(count_words(self.gone.len()))
            .action("Find", find)
            .about(CAUSE);
        window.defer(cx, move |window, cx| {
            Popups::toast(toast, window, cx);
        });
    }

    /// Takes a file for one media, or looks through a folder for all of them.
    pub fn link(
        &mut self,
        media_id: Option<Id>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_searching {
            return;
        }
        self.is_searching = true;
        self.forget_search();
        cx.notify();
        let client = self.session.read(cx).client.clone();
        let place = file_name(&path).to_string();
        let asked = call::<MediaRelink>(&client, Relink { media_id, path });
        cx.spawn_in(window, async move |this, cx| {
            let answer = asked.await;
            this.update_in(cx, |this, window, cx| {
                this.is_searching = false;
                match answer {
                    Ok(relinked) => this.finish(relinked, &place, window, cx),
                    Err(refusal) => this.note = Some(refusal.message.into()),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn finish(
        &mut self,
        relinked: Relinked,
        place: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = relinked.media.len();
        if found == 0 && relinked.wrong.is_empty() {
            self.note = Some(format!("None of them is in {place}.").into());
        }
        self.wrong = relinked.wrong;
        self.take(relinked.missing, window, cx);
        if found == 0 {
            return;
        }
        let found = match found {
            1 => "1 file found".to_string(),
            found => format!("{found} files found"),
        };
        match self.gone.len() {
            0 => {
                Popups::close_sheet(window, cx);
                Popups::toast(Toast::new(found), window, cx);
            }
            left => {
                let left = count_words(left)
                    .replace(" is ", " is still ")
                    .replace(" are ", " are still ");
                self.note = Some(format!("{found}, {left}.").into());
            }
        }
    }

    /// Takes what was dropped or chosen without a word about which media it is for.
    pub fn link_any(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let whole = path.display().to_string();
        if path.is_dir() {
            self.link(None, whole, window, cx);
            return;
        }
        let name = file_name(&whole).to_lowercase();
        let mut gone = self.gone.iter();
        let same = gone.find(|gone| file_name(&gone.path).to_lowercase() == name);
        match (same, self.gone.as_slice()) {
            (Some(gone), _) | (None, [gone]) => {
                self.link(Some(gone.id.clone()), whole, window, cx);
            }
            _ => {
                self.note = Some("Drop it on the file it stands for.".into());
                cx.notify();
            }
        }
    }
}
