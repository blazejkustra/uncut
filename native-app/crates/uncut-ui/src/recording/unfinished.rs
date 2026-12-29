//! Takes that Uncut couldn't add, as it ended before. The user adds them or throws them away.

use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use gpui::{App, Context, Window};
use uncut_protocol::{CaptureRecover, CaptureUnfinished, Nothing, UnfinishedTake, WhichTake, call};

use super::Recording;
use crate::desk::Section;
use crate::menus::open_library;
use crate::parts::{Popups, Run, Toast};

pub(super) const UNFINISHED: &str = "unfinished takes";
const POINTS_FOR: Duration = Duration::from_millis(1600);

impl Recording {
    /// None while a take runs, which isn't finished either.
    pub fn unfinished(&self) -> &[UnfinishedTake] {
        match self.is_busy() {
            true => &[],
            false => &self.unfinished,
        }
    }

    fn list_unfinished(&self, cx: &App) -> impl Future<Output = Vec<UnfinishedTake>> + use<> {
        let session = self.models.session.read(cx);
        let listing = session
            .open()
            .map(|_| call::<CaptureUnfinished>(&session.client, Nothing {}));
        async move {
            match listing {
                Some(listing) => listing.await.unwrap_or_default(),
                None => Vec::new(),
            }
        }
    }

    pub(super) fn look_for_unfinished(&mut self, cx: &mut Context<Self>) {
        let listing = self.list_unfinished(cx);
        cx.spawn(async move |this, cx| {
            let found = listing.await;
            this.update(cx, |this, cx| {
                this.unfinished = found;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Once for each project that is opened.
    pub(super) fn offer_unfinished(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unfinished.clear();
        let listing = self.list_unfinished(cx);
        cx.spawn_in(window, async move |this, cx| {
            let found = listing.await;
            this.update_in(cx, |this, window, cx| {
                this.unfinished = found;
                this.tell_of_unfinished(window, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn tell_of_unfinished(&self, window: &mut Window, cx: &mut Context<Self>) {
        let toast = match self.unfinished() {
            [] => return,
            [take] => {
                let (added, deleted) = (take.id.clone(), take.id.clone());
                let add = Self::later(cx, move |this, window, cx| {
                    this.add_unfinished(added.clone(), window, cx);
                });
                let delete = Self::later(cx, move |this, window, cx| {
                    this.delete_unfinished(&deleted, window, cx);
                });
                Toast::new("A recording wasn't finished")
                    .action("Delete", delete)
                    .action("Add", add)
            }
            takes => Toast::new(format!("{} recordings weren't finished", takes.len()))
                .action("Show", Self::later(cx, Self::show_unfinished)),
        };
        let toast = toast.about(UNFINISHED);
        window.defer(cx, move |window, cx| {
            Popups::toast(toast, window, cx);
        });
    }

    fn later(
        cx: &Context<Self>,
        run: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Run {
        let this = cx.weak_entity();
        Rc::new(move |window, cx| {
            this.update(cx, |this, cx| run(this, window, cx)).ok();
        })
    }

    fn show_unfinished(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        open_library(Section::Media, &self.models, window, cx);
        self.pointing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POINTS_FOR).await;
            this.update(cx, |this, cx| {
                this.pointing = None;
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Whether the unfinished takes stand out for a moment.
    pub fn points_at_unfinished(&self) -> bool {
        self.pointing.is_some()
    }

    pub fn add_unfinished(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.unfinished.retain(|take| take.id != id);
        Popups::close_about(UNFINISHED, window, cx);
        let client = self.models.session.read(cx).client.clone();
        let adding = call::<CaptureRecover>(&client, WhichTake { id });
        cx.spawn_in(window, async move |this, cx| {
            let added = adding.await;
            this.update_in(cx, |this, window, cx| {
                let toast = match added {
                    Ok(saved) => {
                        let place = match saved.items.is_empty() {
                            true => "in Media",
                            false => "on the timeline",
                        };
                        let items = saved.items.into_iter();
                        this.placed = items.map(|item| item.item_id).collect();
                        this.select_placed(cx);
                        let done = format!("{} is {place}.", saved.name);
                        let left_out = saved.left_out.into_iter().chain([done]);
                        Toast::new(left_out.collect::<Vec<_>>().join(" "))
                    }
                    Err(refusal) => Toast::error(refusal.message),
                };
                Popups::toast(toast, window, cx);
                this.look_for_unfinished(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// It goes to the Bin.
    pub fn delete_unfinished(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let take = self.unfinished.iter().find(|take| take.id == id);
        let Some(take) = take else { return };
        let toast = match self.models.host.move_to_bin(Path::new(&take.path)) {
            Ok(_) => Toast::new("The recording is in the Bin"),
            Err(why) => Toast::error(format!("The recording couldn't be deleted: {why}")),
        };
        Popups::toast(toast, window, cx);
        self.look_for_unfinished(cx);
    }
}
