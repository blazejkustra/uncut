//! Fonts that a project asks for and that aren't on the computer that writes the film.

use gpui::{Context, Entity, Task};
use uncut_protocol::{Nothing, ProjectCheck, call};

use crate::desk::Models;
use crate::session::Session;

const RULE: &str = "font-missing";

pub struct Fonts {
    session: Entity<Session>,
    /// The project and its revision that was asked about last.
    asked: Option<(String, u64)>,
    asking: Option<Task<()>>,
    /// What is missing and what is used instead, a sentence each.
    pub missing: Vec<String>,
}

impl Fonts {
    pub fn new(models: &Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |this, _, cx| this.ask(cx))
            .detach();
        let mut fonts = Self {
            session: models.session.clone(),
            asked: None,
            asking: None,
            missing: Vec::new(),
        };
        fonts.ask(cx);
        fonts
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let open = session.open().map(|open| &open.snapshot);
        let now = open.map(|open| (open.dir.clone(), open.revision));
        if now.is_none() || now == self.asked {
            return;
        }
        self.asked = now;
        let asked = call::<ProjectCheck>(&session.client, Nothing {});
        self.asking = Some(cx.spawn(async move |this, cx| {
            let Ok(found) = asked.await else { return };
            let fonts = found.checks.into_iter().filter(|check| check.rule == RULE);
            let missing = fonts.map(|check| check.message).collect();
            this.update(cx, |this, cx| {
                this.missing = missing;
                cx.notify();
            })
            .ok();
        }));
    }
}
