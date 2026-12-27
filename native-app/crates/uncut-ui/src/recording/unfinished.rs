//! Takes that Uncut couldn't add, as it ended before. The user adds them or throws them away.

use std::path::Path;
use std::rc::Rc;

use gpui::{App, Context, Window};
use uncut_protocol::{CaptureRecover, CaptureUnfinished, Nothing, UnfinishedTake, WhichTake, call};

use super::Recording;
use crate::desk::Section;
use crate::menus::open_library;
use crate::parts::{Popups, Toast};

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
        let text = match self.unfinished().len() {
            0 => return,
            1 => "A recording wasn't finished".to_string(),
            count => format!("{count} recordings weren't finished"),
        };
        let models = self.models.clone();
        let show = move |window: &mut Window, cx: &mut App| {
            open_library(Section::Media, &models, window, cx);
        };
        let toast = Toast::new(text).action("Show", Rc::new(show));
        window.defer(cx, move |window, cx| {
            Popups::toast(toast, window, cx);
        });
    }

    pub fn add_unfinished(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.unfinished.retain(|take| take.id != id);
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
