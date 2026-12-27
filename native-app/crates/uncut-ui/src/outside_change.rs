//! Says when somebody else changed the open project on the disk, and what.

use std::rc::Rc;

use gpui::{App, Context, Entity, Window};
use tokio::sync::mpsc;
use uncut_protocol::{
    HistoryEntry, HistoryState, HistorySubscribe, Nothing, RevisionAuthor, Subscription, subscribe,
};

use crate::left_out;
use crate::parts::{Popups, Toast};
use crate::session::Session;

pub struct OutsideChanges {
    session: Entity<Session>,
    /// The project and the newest version of it that is known.
    seen: Option<(String, u64)>,
    _updates: Subscription,
}

fn news(before: Option<&(String, u64)>, now: &HistoryState) -> Vec<HistoryEntry> {
    let Some((_, seen)) = before.filter(|(dir, _)| *dir == now.dir) else {
        return Vec::new();
    };
    let newer = now.entries.iter().filter(|entry| entry.revision > *seen);
    let outside = newer.filter(|entry| entry.author == RevisionAuthor::External);
    outside.cloned().collect()
}

impl OutsideChanges {
    pub fn new(session: &Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let client = session.read(cx).client.clone();
        let (send, mut receive) = mpsc::unbounded_channel();
        let updates = subscribe::<HistorySubscribe>(&client, Nothing {}, move |update| {
            send.send(update).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Some(Ok(state)) = receive.recv().await {
                let taken = this.update_in(cx, |this, window, cx| this.take(state, window, cx));
                if taken.is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            session: session.clone(),
            seen: None,
            _updates: updates,
        }
    }

    fn take(&mut self, now: Option<HistoryState>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(now) = now else {
            self.seen = None;
            return;
        };
        let news = news(self.seen.as_ref(), &now);
        self.seen = Some((now.dir, now.revision));
        let lines = news.iter().flat_map(|entry| match entry.lines.is_empty() {
            true => vec![entry.label.clone()],
            false => entry.lines.clone(),
        });
        let session = self.session.read(cx);
        let lines: Vec<String> = lines.map(|line| session.in_words(&line)).collect();
        if !lines.is_empty() {
            tell(lines, window, cx);
        }
    }
}

fn tell(lines: Vec<String>, window: &mut Window, cx: &mut App) {
    let changes = match lines.len() {
        1 => "1 change".to_string(),
        count => format!("{count} changes"),
    };
    let see = Rc::new(move |window: &mut Window, cx: &mut App| {
        left_out::list("Changed outside Uncut", &lines, window, cx);
    });
    let toast = Toast::new(format!("Another app changed this project: {changes}"));
    Popups::toast(toast.action("See what", see), window, cx);
}
