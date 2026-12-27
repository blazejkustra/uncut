//! A recording that an agent asked for and the user allowed.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{AppContext as _, Context, Window};
use uncut_media::capture::{Access, CaptureProblem, Part, Recorded, Right, Source, SourceKind};

use super::choice::{Choice, Pick};
use super::{Recording, Seen};
use crate::agent::{Order, TakeAsked, TakeMade};
use crate::parts::{Popups, Toast};
use crate::shell::record::open_for_agent;

/// What the window looks after.
pub(super) struct Asked {
    take: TakeAsked,
    is_answered: bool,
}

impl Recording {
    fn card(&self) -> Option<&String> {
        self.asked.as_ref().map(|asked| &asked.take.card)
    }

    /// Starts what an agent waits for, and drops what it doesn't wait for any more.
    pub(super) fn follow_agents(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.models.talk.read(cx).state().take.clone();
        if wanted.as_ref().map(|it| &it.card) == self.card() {
            return;
        }
        self.asked = None;
        if self.is_for_agent() {
            self.cancel(cx);
        }
        let Some(asked) = wanted else {
            return;
        };
        self.asked = Some(Asked {
            take: asked.clone(),
            is_answered: false,
        });
        if self.is_busy() {
            let why = "Uncut is recording something else at the moment.";
            self.tell_agent(Err(why.to_string()), cx);
            return;
        }
        self.find_source(asked, window, cx);
    }

    fn find_source(&mut self, asked: TakeAsked, window: &mut Window, cx: &mut Context<Self>) {
        let recorder = Arc::clone(&self.recorder);
        let seen = cx.background_spawn(async move {
            let access = match recorder.access(Right::Screen) {
                Access::NotAsked => recorder.ask(Right::Screen),
                known => known,
            };
            (access == Access::Allowed).then(|| Seen::now(&*recorder, Some(String::new())))
        });
        cx.spawn_in(window, async move |this, cx| {
            let seen = seen.await;
            this.update_in(cx, |this, window, cx| {
                if this.card() != Some(&asked.card) {
                    return;
                }
                let Some(seen) = seen else {
                    let why = CaptureProblem::NotAllowed(Right::Screen).to_string();
                    this.tell_agent(Err(why.clone()), cx);
                    Popups::toast(Toast::error(why), window, cx);
                    return;
                };
                let source = named(&seen.there.sources, asked.source.as_deref()).cloned();
                this.access.extend(seen.access);
                this.there = seen.there;
                match source {
                    Some(source) => this.take_for_agent(source, window, cx),
                    None => {
                        let this = cx.entity();
                        window.defer(cx, move |window, cx| open_for_agent(&this, window, cx));
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn take_for_agent(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        let Some(asked) = self.asked.as_ref().map(|asked| asked.take.clone()) else {
            return;
        };
        let choice = Choice {
            source: Some(source.id.clone()),
            camera: Pick::Off,
            microphone: match asked.with_microphone {
                true if self.choice.microphone.is_on() => self.choice.microphone.clone(),
                true => Pick::Usual,
                false => Pick::Off,
            },
            system: false,
            plays: Some(false),
            places: false,
            ..self.choice.clone()
        };
        self.take(choice, Some(source), Some(asked), window, cx);
    }

    /// The user closed the choice of what to record.
    pub fn nothing_picked(&mut self, cx: &mut Context<Self>) {
        if !self.is_for_agent() {
            self.tell_agent(Err("The user picked nothing to record.".to_string()), cx);
        }
    }

    pub(super) fn is_for_agent(&self) -> bool {
        self.taking
            .as_ref()
            .is_some_and(|taking| taking.agent.is_some())
    }

    pub(super) fn give_to_agent(
        &mut self,
        recorded: Result<Recorded, CaptureProblem>,
        cx: &mut Context<Self>,
    ) {
        let made = recorded.map_err(|problem| problem.to_string());
        let made = made.and_then(|recorded| {
            let screen = recorded
                .parts
                .into_iter()
                .find(|it| it.part == Part::Screen);
            screen
                .map(|it| it.path)
                .ok_or_else(|| "The screen gave no picture.".to_string())
        });
        let path = made.as_ref().ok().cloned();
        if !self.tell_agent(made, cx)
            && let Some(path) = path
        {
            let folder = self
                .taking
                .as_ref()
                .and_then(|taking| taking.folder.clone());
            self.folders.remove(&folder.unwrap_or(path));
        }
        self.leave(cx);
    }

    /// Each card is answered once. False when nobody waits for the answer.
    pub(super) fn tell_agent(
        &mut self,
        made: Result<PathBuf, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(asked) = self.asked.as_mut().filter(|asked| !asked.is_answered) else {
            return false;
        };
        asked.is_answered = true;
        let source = self
            .taking
            .as_ref()
            .and_then(|taking| taking.source.as_ref());
        self.models.talk.read(cx).order(Order::TakeMade(TakeMade {
            card: asked.take.card.clone(),
            source: source.map(|source| source.name.clone()),
            made,
        }));
        true
    }
}

/// The screen or window that an agent named, or the only screen when it named none.
fn named<'a>(sources: &'a [Source], name: Option<&str>) -> Option<&'a Source> {
    let Some(name) = name else {
        let mut screens = sources.iter().filter(|it| it.kind == SourceKind::Screen);
        return screens.next().filter(|_| screens.next().is_none());
    };
    let name = name.to_lowercase();
    let is_like = |text: &str| text.to_lowercase().contains(&name);
    let by_title = sources.iter().find(|it| is_like(&it.name));
    by_title.or_else(|| {
        sources
            .iter()
            .find(|it| it.app.as_deref().is_some_and(is_like))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str, kind: SourceKind, name: &str, app: Option<&str>) -> Source {
        Source {
            id: id.into(),
            kind,
            name: name.into(),
            app: app.map(str::to_string),
            place: [0.0, 0.0, 1280.0, 720.0],
        }
    }

    #[test]
    fn an_agent_names_a_window_by_its_title_or_app() {
        let mut sources = vec![
            source("screen:1", SourceKind::Screen, "Screen 1", None),
            source("window:2", SourceKind::Window, "Recipes", Some("Safari")),
        ];
        let id = |sources: &[Source], name| named(sources, name).map(|it| it.id.clone());
        assert_eq!(id(&sources, Some("safari")).as_deref(), Some("window:2"));
        assert_eq!(id(&sources, None).as_deref(), Some("screen:1"));
        assert_eq!(id(&sources, Some("Chrome")), None);
        sources.push(source("screen:3", SourceKind::Screen, "Screen 2", None));
        assert_eq!(id(&sources, None), None);
    }
}
