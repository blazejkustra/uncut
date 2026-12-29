//! Making a voice of a recording the user has the right to use.

use std::path::PathBuf;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_model::MediaKind;
use uncut_protocol::{CloneVoice, GeneratorChoice};

use super::booth::{Booth, LONGEST, SHORTEST};
use super::options::option_row;
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Button, Change, NumberField, Segments, Select, Switch, TextField, words};
use crate::theme;
use crate::voices::Voices;

const USUAL_NAME: &str = "My voice";
const USUAL_LANGUAGE: &str = "en";
const LONGEST_NAME: usize = 60;

#[derive(Clone, Copy, PartialEq)]
enum From {
    Record,
    Clip,
    File,
}

const SOURCES: [(From, &str); 3] = [
    (From::Record, "Record"),
    (From::Clip, "Project clip"),
    (From::File, "File"),
];

pub(super) struct CloneForm {
    models: Models,
    voices: Entity<Voices>,
    booth: Entity<Booth>,
    from: From,
    /// The id of a media.
    clip: Option<String>,
    file: Option<PathBuf>,
    start: f64,
    seconds: f64,
    says: Entity<InputState>,
    name: Entity<InputState>,
    languages: Vec<GeneratorChoice>,
    language: Option<String>,
    has_right: bool,
}

/// What was chosen, before the name and the yes.
struct Chosen {
    media: Option<String>,
    path: Option<String>,
    start: f64,
    seconds: f64,
    transcript: Option<String>,
}

impl CloneForm {
    pub fn new(
        models: &Models,
        voices: &Entity<Voices>,
        languages: Vec<GeneratorChoice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let booth = cx.new(|cx| Booth::new(models, window, cx));
        cx.observe(&booth, |_, _, cx| cx.notify()).detach();
        cx.observe(voices, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        let says = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Leave empty to have it written down")
        });
        let name = cx.new(|cx| InputState::new(window, cx).default_value(USUAL_NAME));
        for field in [&says, &name] {
            cx.subscribe(field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
        }
        Self {
            models: models.clone(),
            voices: voices.clone(),
            booth,
            from: From::Record,
            clip: None,
            file: None,
            start: 0.0,
            seconds: 10.0,
            says,
            name,
            languages,
            language: None,
            has_right: false,
        }
    }

    /// The clips of the project that have a sound, by id and name.
    fn clips(&self, cx: &Context<Self>) -> Vec<(String, String)> {
        let board = self.models.session.read(cx).kept_board();
        let media = board.iter().flat_map(|board| &board.project.media);
        let heard = media.filter(|it| matches!(it.kind, MediaKind::Audio | MediaKind::Video));
        heard
            .map(|it| (it.id.to_string(), it.name.to_string()))
            .collect()
    }

    fn chosen(&self, cx: &Context<Self>) -> Option<Chosen> {
        if self.from == From::Record {
            let reading = self.booth.read(cx).reading()?.clone();
            return Some(Chosen {
                media: None,
                path: Some(reading.path.display().to_string()),
                start: 0.0,
                seconds: (reading.seconds * 10.0).floor() / 10.0,
                transcript: Some(reading.script),
            });
        }
        let is_clip = self.from == From::Clip;
        let clips = self.clips(cx);
        let kept = clips.iter().find(|(id, _)| Some(id) == self.clip.as_ref());
        let clip = kept.or(clips.first()).map(|(id, _)| id.clone());
        let file = self.file.as_ref().map(|file| file.display().to_string());
        let (media, path) = match is_clip {
            true => (Some(clip?), None),
            false => (None, Some(file?)),
        };
        let says = self.says.read(cx).value().trim().to_string();
        Some(Chosen {
            media,
            path,
            start: self.start,
            seconds: self.seconds,
            transcript: (!says.is_empty()).then_some(says),
        })
    }

    fn obstacle(&self, chosen: Option<&Chosen>, cx: &Context<Self>) -> Option<&'static str> {
        if chosen.is_none() {
            return Some(match self.from {
                From::Record => "Record yourself first",
                From::Clip => "This project has no clip with a sound",
                From::File => "Choose a file first",
            });
        }
        if self.name.read(cx).value().trim().is_empty() {
            return Some("Give the voice a name");
        }
        (!self.has_right).then_some("Confirm that you may use this voice")
    }

    fn clone_it(&self, cx: &mut Context<Self>) {
        let chosen = self.chosen(cx);
        if self.obstacle(chosen.as_ref(), cx).is_some() {
            return;
        }
        let Some(chosen) = chosen else {
            return;
        };
        let is_written = chosen.transcript.is_some();
        let usual = is_written.then(|| USUAL_LANGUAGE.to_string());
        let name = self.name.read(cx).value();
        let asked = CloneVoice {
            media: chosen.media,
            path: chosen.path,
            start: Some(chosen.start),
            seconds: Some(chosen.seconds),
            name: name.trim().chars().take(LONGEST_NAME).collect(),
            language: self.language.clone().or(usual),
            transcript: chosen.transcript,
            consent: self.has_right,
        };
        self.voices
            .update(cx, |voices, cx| voices.clone_voice(asked, cx));
    }

    fn sources(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        let names = SOURCES.map(|(_, name)| (name.into(), SharedString::default()));
        let chosen = SOURCES.iter().position(|(from, _)| *from == self.from);
        let sources = Segments::new(
            "voice-from",
            "Voice from",
            names,
            chosen.unwrap_or_default(),
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.from = SOURCES[index].0;
                    this.has_right = false;
                    cx.notify();
                });
            },
        );
        div().flex().child(sources).into_any_element()
    }

    fn clip_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let clips = self.clips(cx);
        if clips.is_empty() {
            let text =
                "This project has no audio or video yet. Record your voice or choose a file.";
            return words(text, theme::BODY, theme::TEXT_2)
                .whitespace_normal()
                .into_any_element();
        }
        let at = clips
            .iter()
            .position(|(id, _)| Some(id) == self.clip.as_ref());
        let (ids, names): (Vec<_>, Vec<_>) = clips.into_iter().unzip();
        let view = cx.entity();
        let select = Select::new(
            "clip",
            "Clip",
            names,
            at.or(Some(0)),
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.clip = ids.get(index).cloned();
                    cx.notify();
                });
            },
        );
        option_row("Clip", select)
    }

    fn file_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let name = self.file.as_ref().and_then(|file| file.file_name());
        let name = name.map(|name| name.to_string_lossy().into_owned());
        let name = name.unwrap_or_else(|| "Choose a file".to_string());
        let choose = Button::secondary("choose-voice-file", name)
            .with_icon(Icon::File)
            .on_press(cx.listener(|_, _, window, cx| Self::choose_file(window, cx)));
        option_row("File", choose)
    }

    fn choose_file(window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        };
        let asked = crate::away::choose(options, window, cx);
        cx.spawn(async move |this, cx| {
            let Some(paths) = asked.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.file = paths.into_iter().next();
                this.has_right = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn seconds_field(
        name: &'static str,
        (value, range): (f64, (f64, f64)),
        set: fn(&mut Self, f64),
        cx: &Context<Self>,
    ) -> AnyElement {
        let view = cx.entity();
        let field = NumberField::new(
            name,
            name,
            value,
            format!("{value} s"),
            move |change, _, cx| {
                let (Change::Drag(value) | Change::Set(value)) = change else {
                    return;
                };
                view.update(cx, |this, cx| {
                    set(this, (value * 10.0).round() / 10.0);
                    cx.notify();
                });
            },
        );
        let field = field
            .range(range.0, range.1)
            .step(0.5)
            .without_label()
            .width(72.0);
        option_row(name, field)
    }

    fn language_row(&self, is_written: bool, cx: &mut Context<Self>) -> AnyElement {
        let heard = (!is_written).then(|| (None, "The one that is heard".to_string()));
        let known = self.languages.iter();
        let known = known.map(|it| (Some(it.value.clone()), it.label.clone()));
        let (values, names): (Vec<_>, Vec<_>) = heard.into_iter().chain(known).unzip();
        let usual = is_written.then(|| USUAL_LANGUAGE.to_string());
        let now = self.language.clone().or(usual);
        let chosen = values.iter().position(|value| *value == now);
        let view = cx.entity();
        let name = "Language of the recording";
        let select = Select::new(
            "clone-language",
            name,
            names,
            chosen,
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.language = values.get(index).cloned().flatten();
                    cx.notify();
                });
            },
        );
        option_row("Language", select)
    }

    fn part_of_a_file(&self, cx: &mut Context<Self>) -> AnyElement {
        let hint = format!(
            "Pick {SHORTEST} to {LONGEST} s of one person talking with no music. About 10 s works best."
        );
        let day = 24.0 * 3600.0;
        let start = (self.start, (0.0, day));
        let length = (self.seconds, (SHORTEST, LONGEST));
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(Self::seconds_field(
                "Starts at",
                start,
                |it, to| it.start = to,
                cx,
            ))
            .child(Self::seconds_field(
                "Length",
                length,
                |it, to| it.seconds = to,
                cx,
            ))
            .child(words(hint, theme::SMALL, theme::TEXT_3).whitespace_normal())
            .child(labelled("What it says", &self.says))
            .into_any_element()
    }

    fn consent(&self, cx: &mut Context<Self>) -> AnyElement {
        let text = match self.from {
            From::Record => "This is my own voice and I agree to clone it",
            _ => "I have the right to use this voice",
        };
        let view = cx.entity();
        let switch = Switch::new("may-clone", text, self.has_right, move |on, _, cx| {
            view.update(cx, |this, cx| {
                this.has_right = on;
                cx.notify();
            });
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .py(px(4.0))
            .child(
                words(text, theme::BODY, theme::TEXT)
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal(),
            )
            .child(switch)
            .into_any_element()
    }

    fn fields(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let chosen = self.chosen(cx);
        let mut fields = vec![self.sources(cx)];
        match self.from {
            From::Record => fields.push(self.booth.clone().into_any_element()),
            From::Clip => fields.push(self.clip_row(cx)),
            From::File => fields.push(self.file_row(cx)),
        }
        let Some(chosen) = &chosen else {
            return fields;
        };
        if self.from != From::Record {
            fields.push(self.part_of_a_file(cx));
        }
        fields.push(self.language_row(chosen.transcript.is_some(), cx));
        fields.push(labelled("Name of the voice", &self.name));
        fields.push(self.consent(cx));
        let obstacle = self.obstacle(Some(chosen), cx);
        let clone = Button::secondary("clone-voice", "Clone the voice")
            .disabled(obstacle)
            .on_press(cx.listener(|this, _, _, cx| this.clone_it(cx)));
        fields.push(div().flex().child(clone).into_any_element());
        fields
    }
}

fn labelled(name: &'static str, field: &Entity<InputState>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(words(name, theme::BODY, theme::TEXT_2))
        .child(TextField::new(name, field))
        .into_any_element()
}

impl Render for CloneForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("clone-form")
            .role(Role::Group)
            .aria_label("Clone a voice")
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(self.fields(cx))
    }
}
