//! New versions of the app: when to look for one, and the quiet notice when it is ready.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Global, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, div, px,
};
use tokio::sync::mpsc;
use uncut_core::release::{Channel, VERSION};

use crate::leaving;
use crate::parts::{Button, Look as _, words};
use crate::theme;

/// The window, the service and the project come first.
const FIRST_CHECK: Duration = Duration::from_secs(30);
const CHECK_EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// How often a check or a notice that waits for an export looks whether it is over.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// How long "You're up to date" stays.
const SAID_FOR: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    Checking,
    /// There is no newer version.
    None,
    Downloading {
        version: String,
        part: f64,
    },
    Ready {
        version: String,
    },
    /// The app is to quit now, and starts again by itself.
    Restarting,
    Failed(String),
}

pub type TellUpdate = Box<dyn Fn(Update)>;

/// Downloads new versions and installs them. Main thread only.
pub trait Updater {
    fn check(&self);
    /// Tells `Restarting` when it is under way. Without this a version that is ready is installed when
    /// the app quits. False when nothing is ready.
    fn install(&self) -> bool;
}

/// Begins to look for updates, or says why this build has none.
pub type StartUpdates = Box<dyn FnOnce(TellUpdate) -> Result<Rc<dyn Updater>, SharedString>>;

pub struct Updates {
    updater: Result<Rc<dyn Updater>, SharedString>,
    now: Option<Update>,
    /// The user asked, so also what is no news shows.
    is_asked: bool,
    is_hidden: bool,
    /// Something runs that a restart would end.
    waits: bool,
}

struct Shared(Entity<Updates>);

impl Global for Shared {}

pub fn install(start: StartUpdates, first: Option<Duration>, cx: &mut App) {
    let (send, mut receive) = mpsc::unbounded_channel();
    let tell: TellUpdate = Box::new(move |update| {
        send.send(update).ok();
    });
    let updates = cx.new(|cx| {
        cx.spawn(async move |this, cx| {
            while let Some(update) = receive.recv().await {
                if this
                    .update(cx, |this: &mut Updates, cx| this.take(update, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Updates {
            updater: start(tell),
            now: None,
            is_asked: false,
            is_hidden: false,
            waits: false,
        }
    });
    if updates.read(cx).updater.is_ok() {
        look_now_and_then(&updates, first.unwrap_or(FIRST_CHECK), cx);
    }
    cx.set_global(Shared(updates));
}

fn look_now_and_then(updates: &Entity<Updates>, first: Duration, cx: &App) {
    let updates = updates.downgrade();
    cx.spawn(async move |cx| {
        let mut wait = first;
        loop {
            cx.background_executor().timer(wait).await;
            while cx.update(|cx| leaving::is_busy(cx)) {
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
            if updates.update(cx, |this, _| this.look()).is_err() {
                break;
            }
            wait = CHECK_EVERY;
        }
    })
    .detach();
}

pub fn updates(cx: &App) -> Entity<Updates> {
    cx.global::<Shared>().0.clone()
}

/// For the menu and the Settings.
pub fn check_now(cx: &mut App) {
    updates(cx).update(cx, |this, cx| {
        (this.is_asked, this.is_hidden) = (true, false);
        this.look();
        cx.notify();
    });
}

/// Asks about what still runs, as quitting does.
pub fn restart(cx: &mut App) {
    leaving::leave_app(cx, |cx| {
        let updater = updates(cx).read(cx).updater.clone();
        if let Ok(updater) = updater {
            updater.install();
        }
    });
}

impl Updates {
    /// Why this build has none.
    pub fn locked(&self) -> Option<SharedString> {
        self.updater.as_ref().err().cloned()
    }

    fn look(&self) {
        let is_under_way = matches!(
            self.now,
            Some(Update::Checking | Update::Downloading { .. } | Update::Ready { .. })
        );
        if let (Ok(updater), false) = (&self.updater, is_under_way) {
            updater.check();
        }
    }

    fn take(&mut self, update: Update, cx: &mut Context<Self>) {
        match &update {
            Update::Restarting => cx.defer(|cx| cx.quit()),
            Update::Ready { .. } => {
                self.is_hidden = false;
                self.wait_for_quiet(cx);
            }
            Update::None => self.forget_later(cx),
            Update::Failed(why) => {
                eprintln!("No update: {why}");
                self.forget_later(cx);
            }
            Update::Checking | Update::Downloading { .. } => {}
        }
        self.now = Some(update);
        cx.notify();
    }

    fn wait_for_quiet(&mut self, cx: &mut Context<Self>) {
        self.waits = true;
        cx.spawn(async move |this, cx| {
            while cx.update(|cx| leaving::is_busy(cx)) {
                cx.background_executor().timer(LOOK_AGAIN).await;
            }
            this.update(cx, |this, cx| {
                this.waits = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn forget_later(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAID_FOR).await;
            this.update(cx, |this, cx| {
                if matches!(this.now, Some(Update::None | Update::Failed(_))) {
                    (this.now, this.is_asked) = (None, false);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// In words, for the Settings.
    pub fn status(&self) -> SharedString {
        let product = Channel::own().product();
        match &self.now {
            Some(Update::Checking) => "Looking for a newer version".into(),
            Some(Update::None) => format!("{product} {VERSION} is the newest version").into(),
            Some(Update::Downloading { version, part }) => {
                format!("Downloading {version}, {:.0} %", part * 100.0).into()
            }
            Some(Update::Ready { version }) => {
                format!("{version} is ready, and is installed when Uncut quits").into()
            }
            Some(Update::Restarting) => "Restarting".into(),
            Some(Update::Failed(_)) => "Uncut couldn't look for a newer version".into(),
            None => "Uncut looks for them by itself, and asks before it restarts".into(),
        }
    }

    pub fn is_ready(&self) -> bool {
        matches!(self.now, Some(Update::Ready { .. }))
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        self.is_hidden = true;
        cx.notify();
    }

    /// What the notice says, and whether it offers the restart.
    fn news(&self) -> Option<(SharedString, bool)> {
        if self.is_hidden {
            return None;
        }
        match self.now.as_ref()? {
            Update::Ready { version } if !self.waits => {
                Some((format!("Uncut {version} is ready").into(), true))
            }
            Update::Ready { .. } | Update::Restarting => None,
            _ => self.is_asked.then(|| (self.status(), false)),
        }
    }
}

/// Lies in the corner of every window.
pub fn notice(cx: &App) -> Option<AnyElement> {
    let updates = updates(cx);
    let (text, is_ready) = updates.read(cx).news()?;
    let later = updates.downgrade();
    let close = Button::quiet("update-later", if is_ready { "Later" } else { "Close" })
        .colour(theme::TEXT_2)
        .height(theme::DENSE)
        .on_press(move |_, _, cx| {
            later.update(cx, Updates::hide).ok();
        });
    let restart = is_ready.then(|| {
        Button::secondary("update-restart", "Restart to update")
            .height(theme::DENSE)
            .on_press(|_, _, cx| cx.defer(restart))
    });
    let bar = div()
        .id("update")
        .role(Role::Status)
        .aria_label(text.clone())
        .occlude()
        .popover()
        .flex()
        .items_center()
        .gap(px(8.0))
        .h(px(40.0))
        .pl(px(12.0))
        .pr(px(6.0))
        .rounded(theme::RADIUS_BLOCK)
        .child(words(text, theme::BODY, theme::TEXT))
        .children(restart)
        .child(close);
    let corner = div().absolute().bottom(px(16.0)).right(px(16.0)).child(bar);
    Some(corner.into_any_element())
}
