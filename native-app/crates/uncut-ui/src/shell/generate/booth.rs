//! Where the user reads a text aloud, so that a voice can be made of the recording.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    Task, Window, div, px, relative,
};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use uncut_media::capture::{
    Access, CaptureProblem, Device, Input, Recorder, Right, Take, TakePlan,
};

use super::options::option_row;
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, Look as _, Select, words};
use crate::shell::record::{clock, meter};
use crate::sounds::{Heard, Listening};
use crate::theme;

const SCRIPTS: [&str; 4] = [
    "The morning light crossed the quiet harbour as the first boats set out, and I spoke at an easy pace.",
    "Every good story starts with a small surprise. Let me show you something that changed how I work.",
    "When the rain stopped, the street smelled of wet stone and fresh bread, and we walked home slowly.",
    "A quick tip before we start: keep it short, keep it clear, and say it like you mean it.",
];
const WORDS_PER_SECOND: f64 = 2.5;
const TICK: Duration = Duration::from_millis(66);
pub(super) const SHORTEST: f64 = 3.0;
pub(super) const LONGEST: f64 = 15.0;

/// A recording that can become a voice.
#[derive(Clone)]
pub(super) struct Reading {
    pub path: PathBuf,
    pub seconds: f64,
    pub script: String,
}

enum Stage {
    Ready,
    Opening,
    Recording(Box<dyn Take>),
    Saving,
    /// It was cut when the time ran out before the text did.
    Done {
        reading: Reading,
        is_cut: bool,
    },
}

pub(super) struct Booth {
    recorder: Arc<dyn Recorder>,
    models: Models,
    script: Entity<TextareaState>,
    access: Option<Access>,
    microphones: Vec<Device>,
    /// Its id.
    microphone: Option<String>,
    stage: Stage,
    levels: (f32, f32),
    problem: Option<SharedString>,
    work: Option<Task<()>>,
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn seconds_to_read(text: &str) -> f64 {
    text.split_whitespace().count() as f64 / WORDS_PER_SECOND
}

/// Why this text can't be read into one recording.
fn obstacle(text: &str) -> Option<String> {
    let seconds = seconds_to_read(text);
    if seconds == 0.0 {
        return Some("Write something to read aloud first".to_string());
    }
    let is_long = seconds > LONGEST - 1.0;
    is_long.then(|| {
        format!(
            "This takes about {} s to read. Shorten it to fit in {LONGEST} s.",
            seconds.round()
        )
    })
}

impl Booth {
    pub fn new(models: &Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let script = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .default_value(SCRIPTS[0])
        });
        cx.subscribe(&script, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.forget(cx);
            }
        })
        .detach();
        cx.observe(&models.listening, |_, _, cx| cx.notify())
            .detach();
        cx.on_release(|this, cx| {
            let listening = this.models.listening.clone();
            listening.update(cx, Listening::stop);
        })
        .detach();
        let booth = Self {
            recorder: Arc::clone(&models.studio.recorder),
            models: models.clone(),
            script,
            access: None,
            microphones: Vec::new(),
            microphone: None,
            stage: Stage::Ready,
            levels: (0.0, 0.0),
            problem: None,
            work: None,
        };
        booth.look(cx);
        booth
    }

    pub fn reading(&self) -> Option<&Reading> {
        match &self.stage {
            Stage::Done {
                reading,
                is_cut: false,
            } => Some(reading),
            _ => None,
        }
    }

    fn is_busy(&self) -> bool {
        !matches!(self.stage, Stage::Ready | Stage::Done { .. })
    }

    /// The words changed, so what was recorded says something else.
    fn forget(&mut self, cx: &mut Context<Self>) {
        if matches!(self.stage, Stage::Done { .. }) {
            self.stage = Stage::Ready;
        }
        cx.notify();
    }

    fn look(&self, cx: &mut Context<Self>) {
        let recorder = Arc::clone(&self.recorder);
        let seen = cx.background_spawn(async move {
            (recorder.access(Right::Microphone), recorder.microphones())
        });
        cx.spawn(async move |this, cx| {
            let (access, microphones) = seen.await;
            this.update(cx, |this, cx| {
                this.access = Some(access);
                this.microphones = microphones;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn other_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = tidy(&self.script.read(cx).value());
        let at = SCRIPTS.iter().position(|script| *script == now);
        let next = SCRIPTS[at.map_or(0, |at| (at + 1) % SCRIPTS.len())];
        self.script
            .update(cx, |script, cx| script.set_value(next, window, cx));
        self.forget(cx);
    }

    fn chosen(&self) -> Option<&Device> {
        let named = |id: &String| self.microphones.iter().find(|it| it.id == *id);
        let chosen = self.microphone.as_ref().and_then(named);
        chosen.or(self.microphones.first())
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        let Some(microphone) = self.chosen().map(|it| it.id.clone()) else {
            return;
        };
        self.models.listening.update(cx, Listening::stop);
        self.problem = None;
        self.stage = Stage::Opening;
        self.levels = (0.0, 0.0);
        let (recorder, folders) = (
            Arc::clone(&self.recorder),
            Arc::clone(&self.models.studio.folders),
        );
        let opening = cx.background_spawn(async move {
            if recorder.access(Right::Microphone) == Access::NotAsked {
                recorder.ask(Right::Microphone);
            }
            let file = folders.voice().map_err(CaptureProblem::Failed)?;
            recorder.prepare(&TakePlan {
                fps: 30.0,
                inputs: vec![(Input::Microphone(microphone), file)],
                left_out: Vec::new(),
            })
        });
        self.work = Some(cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let begun = this.update(cx, |this, cx| {
                match opened {
                    Ok(mut take) => {
                        take.begin();
                        this.access = Some(Access::Allowed);
                        this.stage = Stage::Recording(take);
                    }
                    Err(problem) => this.fail(problem.to_string(), cx),
                }
                cx.notify();
            });
            while begun.is_ok() {
                cx.background_executor().timer(TICK).await;
                if !matches!(this.update(cx, Self::follow), Ok(true)) {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn fail(&mut self, why: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.stage = Stage::Ready;
        self.problem = Some(why.into());
        self.look(cx);
        cx.notify();
    }

    /// Whether the recording goes on.
    fn follow(&mut self, cx: &mut Context<Self>) -> bool {
        let Stage::Recording(take) = &self.stage else {
            return false;
        };
        let level = take.level();
        self.levels.0 = level.max(self.levels.0 * 0.88);
        self.levels.1 = level.max(self.levels.1 * 0.985);
        if take.seconds() >= LONGEST || take.problem().is_some() {
            self.finish(cx);
        }
        cx.notify();
        true
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let Stage::Recording(take) = std::mem::replace(&mut self.stage, Stage::Saving) else {
            return;
        };
        let (is_cut, problem) = (take.seconds() >= LONGEST, take.problem());
        let script = tidy(&self.script.read(cx).value());
        let saving = cx.background_spawn(async move { take.finish() });
        cx.spawn(async move |this, cx| {
            let recorded = saving.await;
            this.update(cx, |this, cx| {
                let recorded = match problem.map_or(recorded, Err) {
                    Ok(recorded) => recorded,
                    Err(problem) => return this.fail(problem.to_string(), cx),
                };
                let part = recorded.parts.into_iter().next();
                let Some(part) = part.filter(|_| recorded.seconds >= SHORTEST) else {
                    return this.fail(
                        format!(
                            "That was under {SHORTEST} seconds. Record again and read the whole text."
                        ),
                        cx,
                    );
                };
                let reading = Reading {
                    path: part.path,
                    seconds: recorded.seconds.min(LONGEST),
                    script,
                };
                this.stage = Stage::Done { reading, is_cut };
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn text(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = self.script.read(cx).value();
        let about = obstacle(&now).unwrap_or_else(|| {
            format!("About {} s to read", seconds_to_read(&now).round().max(1.0))
        });
        let other = Button::quiet("other-text", "Another text")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .disabled(self.is_busy().then_some("It is being read now"))
            .on_press(cx.listener(|this, _, window, cx| this.other_script(window, cx)));
        let field = Textarea::new(&self.script)
            .appearance(false)
            .bordered(false)
            .disabled(self.is_busy())
            .aria_label("Text to read aloud");
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(words("Read this aloud", theme::BODY, theme::TEXT_2))
            .child(other.padding(6.0));
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(head)
            .child(
                div()
                    .rounded(theme::RADIUS_BLOCK)
                    .bg(theme::RAISED)
                    .border_1()
                    .border_color(theme::BORDER_STRONG)
                    .p(px(6.0))
                    .type_size(theme::BODY)
                    .child(field),
            )
            .child(words(about, theme::SMALL, theme::TEXT_3).whitespace_normal())
            .into_any_element()
    }

    fn microphones(&self, cx: &mut Context<Self>) -> AnyElement {
        let ids: Vec<_> = self.microphones.iter().map(|it| it.id.clone()).collect();
        let names: Vec<_> = self.microphones.iter().map(|it| it.name.clone()).collect();
        let now = self.chosen().map(|it| it.id.clone());
        let chosen = ids.iter().position(|id| Some(id) == now.as_ref());
        let view = cx.entity();
        let select = Select::new("microphone", "Microphone", names, chosen, {
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.microphone = ids.get(index).cloned();
                    cx.notify();
                });
            }
        })
        .otherwise("None found")
        .disabled(self.is_busy().then_some("It is in use now"));
        option_row("Microphone", select)
    }

    fn start(&self, label: &'static str, cx: &mut Context<Self>) -> Button {
        let missing = self
            .microphones
            .is_empty()
            .then_some("There is no microphone");
        let missing = missing.map(str::to_string);
        let blocked = missing.or_else(|| obstacle(&self.script.read(cx).value()));
        let opens = matches!(self.stage, Stage::Opening | Stage::Saving);
        let waits = opens.then(|| "One moment".to_string());
        Button::secondary("read-aloud", label)
            .named(format!("{label}, your voice"))
            .with_icon(Icon::Record)
            .disabled(waits.or(blocked))
            .on_press(cx.listener(|this, _, _, cx| this.begin(cx)))
    }

    fn recording(&self, take: &dyn Take, cx: &mut Context<Self>) -> AnyElement {
        let seconds = take.seconds().min(LONGEST);
        let time = format!("{} of {}", clock(seconds), clock(LONGEST));
        let stop = Button::secondary("stop-reading", "Stop")
            .named("Stop, the text is read")
            .with_icon(Icon::Stop)
            .on_press(cx.listener(|this, _, _, cx| this.finish(cx)));
        let next = match seconds < SHORTEST {
            true => "Keep reading",
            false => "Press Stop when you finish the text",
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(words(time, theme::BODY, theme::TEXT).figures())
                    .child(stop),
            )
            .child(meter("reading-level", self.levels.0, self.levels.1))
            .child(words(next, theme::SMALL, theme::TEXT_3))
            .into_any_element()
    }

    fn done(&self, reading: &Reading, is_cut: bool, cx: &mut Context<Self>) -> AnyElement {
        let sound = reading.path.display().to_string();
        let listening = self.models.listening.read(cx);
        let heard = listening.heard(&sound);
        let part = match heard {
            Some(Heard::Part(part)) => part,
            _ => 0.0,
        };
        let problem = listening.problem(&sound).cloned();
        let problem = problem.map(|why| words(why, theme::SMALL, theme::ERROR).whitespace_normal());
        let (picture, name) = match heard {
            Some(_) => (Icon::Pause, "Stop the recording"),
            None => (Icon::Play, "Play the recording"),
        };
        let listening = self.models.listening.clone();
        let play = Button::icon("hear-reading", picture, name).on_press(move |_, _, cx| {
            listening.update(cx, |listening, cx| listening.toggle(&sound, false, cx));
        });
        let line = div()
            .flex_1()
            .h(px(4.0))
            .rounded(px(2.0))
            .overflow_hidden()
            .bg(theme::RAISED)
            .child(div().h_full().w(relative(part)).bg(theme::TEXT_2));
        let length = words(
            format!("{:.1} s", reading.seconds),
            theme::SMALL,
            theme::TEXT_3,
        );
        let warning = is_cut.then(|| {
            let text = format!(
                "Recording stops at {LONGEST} s, so the end may be missing. Shorten the text or read a little faster, then record again."
            );
            words(text, theme::SMALL, theme::WARNING).whitespace_normal()
        });
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(6.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(play)
                    .child(line)
                    .child(length.figures()),
            )
            .children(problem)
            .children(warning)
            .child(self.start("Record again", cx))
            .into_any_element()
    }

    fn refused(&self) -> Option<AnyElement> {
        let text = match self.access? {
            Access::Refused => {
                "macOS doesn't let Uncut use the microphone. Turn Uncut on in System Settings, then come back here."
            }
            Access::Restricted => {
                "This Mac is managed, and its rules turn the microphone off for apps."
            }
            _ => return None,
        };
        let recorder = Arc::clone(&self.recorder);
        let open = Button::secondary("open-privacy", "Open System Settings")
            .on_press(move |_, _, _| recorder.open_settings(Right::Microphone));
        let is_refused = self.access == Some(Access::Refused);
        Some(
            div()
                .id("microphone-rights")
                .role(Role::Status)
                .aria_label(text)
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.0))
                .child(words(text, theme::BODY, theme::TEXT_2).whitespace_normal())
                .children(is_refused.then_some(open))
                .into_any_element(),
        )
    }

    fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        match &self.stage {
            Stage::Recording(take) => self.recording(&**take, cx),
            Stage::Done { reading, is_cut } => self.done(reading, *is_cut, cx),
            _ => div()
                .flex()
                .child(self.start("Record", cx))
                .into_any_element(),
        }
    }
}

impl Render for Booth {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let problem = self.problem.clone();
        let problem = problem.map(|why| {
            words(why.clone(), theme::SMALL, theme::ERROR)
                .id("reading-problem")
                .role(Role::Status)
                .aria_label(why)
                .whitespace_normal()
        });
        let below = match self.refused() {
            Some(refused) => vec![refused],
            None => vec![self.microphones(cx), self.controls(cx)],
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(self.text(cx))
            .children(below)
            .children(problem)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_fits_into_the_longest_recording() {
        assert!(SCRIPTS.iter().all(|script| obstacle(script).is_none()));
        assert!(obstacle(" ").is_some());
        assert!(obstacle(&"word ".repeat(40)).unwrap().contains("16 s"));
    }
}
