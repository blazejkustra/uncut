//! A project whose file something outside Uncut broke: what is wrong with it, and the way back.

use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, px,
};
use jiff::ZonedDateTime;
use uncut_protocol::{BrokenProject, GoodVersion, ProjectAt, ProjectBroken, call};

use crate::parts::{Button, Notice, Popups, Toast, sentence, sheet};
use crate::session::Session;
use crate::theme;
use crate::when::at_time;

const WIDTH: f32 = 480.0;
const KEPT_OPEN: &str = "Uncut still has the version you see. Keeping it leaves the broken file \
                         in the project's folder, under another name.";

struct BrokenSheet {
    session: Entity<Session>,
    dir: String,
    broken: BrokenProject,
    is_open: bool,
}

/// Looks at the file and says what can be done. `otherwise` tells of a file that has no way back.
pub fn show(
    session: &Entity<Session>,
    dir: String,
    otherwise: SharedString,
    window: &mut Window,
    cx: &mut App,
) {
    let client = session.read(cx).client.clone();
    let asked = call::<ProjectBroken>(&client, ProjectAt { dir: dir.clone() });
    let session = session.clone();
    window
        .spawn(cx, async move |cx| {
            let answer = asked.await;
            let done = cx.update(|window, cx| match answer {
                Ok(Some(broken)) => open(session, dir, broken, window, cx),
                Ok(None) => {
                    session.update(cx, |session, cx| session.open_or_reload(dir, window, cx));
                }
                Err(_) => {
                    Popups::toast(Toast::error(otherwise), window, cx);
                }
            });
            done.ok();
        })
        .detach();
}

fn open(
    session: Entity<Session>,
    dir: String,
    broken: BrokenProject,
    window: &mut Window,
    cx: &mut App,
) {
    let is_open = session.read(cx).is_open_at(&dir);
    let view = cx.new(|_| BrokenSheet {
        session,
        dir,
        broken,
        is_open,
    });
    Popups::open_sheet(view.into(), window, cx);
}

fn about(good: &GoodVersion) -> String {
    let time = at_time(&good.at, &ZonedDateTime::now()).unwrap_or_else(|| "earlier".to_owned());
    let label = good.label.trim_end_matches('.');
    format!(
        "The last good version is from {time}, after \"{label}\". Opening it keeps the broken \
         file in the project's folder, under another name."
    )
}

impl Render for BrokenSheet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let good = self.broken.last_good.as_ref();
        let next = match (self.is_open, good) {
            (true, _) => KEPT_OPEN.to_owned(),
            (false, Some(good)) => about(good),
            (false, None) => {
                "Its history has no good version to go back to. Mend the file, or put a copy \
                     from a backup in its place."
                    .to_owned()
            }
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(Notice::new("broken", self.broken.why.clone()))
            .child(sentence(next, theme::BODY, theme::TEXT_2));

        let file = std::path::Path::new(&self.dir).join("project.json");
        let reveal = Button::secondary("show-file", "Show in Finder")
            .on_press(move |_, _, cx| cx.reveal_path(&file));
        let (session, dir) = (self.session.clone(), self.dir.clone());
        let back = Button::primary(
            "open-last-good",
            match self.is_open {
                true => "Keep this version",
                false => "Open last good version",
            },
        )
        .on_press(move |_, window, cx| {
            Popups::close_sheet(window, cx);
            let dir = dir.clone();
            session.update(cx, |session, cx| session.open_last_good(dir, window, cx));
        });
        let mut buttons = vec![reveal.into_any_element()];
        if self.is_open || good.is_some() {
            buttons.push(back.into_any_element());
        }
        let title = match self.is_open {
            true => "Another app broke this project's file",
            false => "This project's file is broken",
        };
        sheet(title, WIDTH, content, buttons)
    }
}
