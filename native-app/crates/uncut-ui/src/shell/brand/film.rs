//! A whole edit kept as a template: its places get the project's own clips and words.

use std::collections::HashMap;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_core::text::{reworded, without_marks};
use uncut_model::MediaKind;
use uncut_protocol::{
    FilledPlace, FilmPlace, PlaceKind, SaveFilm, TemplateInfo, TemplatesSaveFilm, TemplatesUseFilm,
    UseFilm,
};

use super::piece::delete_template;
use super::pieces::{ask_before, back, group, hint, page};
use crate::desk::Models;
use crate::kits::Kits;
use crate::number::clock;
use crate::parts::{Button, Popups, Select, TextField, Toast, go_home, sheet, words};
use crate::theme;

type Close = Box<dyn Fn(&mut Window, &mut App)>;

pub fn about(template: &TemplateInfo) -> String {
    let Some(film) = &template.film else {
        return template.description.clone();
    };
    let of = |kind: PlaceKind| film.places.iter().filter(|it| it.kind == kind).count();
    let count = |number: usize, one: &str, many: &str| match number {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{number} {many}")),
    };
    let length = film.length as f64 / f64::from(film.fps.max(1));
    let parts = [
        Some(clock(length)),
        Some(format!("{} × {}", film.width, film.height)),
        count(of(PlaceKind::Picture), "clip", "clips"),
        count(of(PlaceKind::Text), "text", "texts"),
        count(of(PlaceKind::Sound), "sound", "sounds"),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

pub struct FilmPage {
    models: Models,
    template: TemplateInfo,
    /// The media of each place for clips and sounds. None leaves the place out.
    media: HashMap<String, Option<String>>,
    texts: HashMap<String, Entity<InputState>>,
    is_using: bool,
    close: Close,
    scroll: ScrollHandle,
}

fn fits(kind: PlaceKind, media: MediaKind) -> bool {
    match kind {
        PlaceKind::Picture => media != MediaKind::Audio,
        PlaceKind::Sound => media != MediaKind::Image,
        PlaceKind::Text => false,
    }
}

/// The project's media in their order, again from the first when there are more places.
fn first_choice(
    places: &[FilmPlace],
    media: &[(String, MediaKind)],
) -> HashMap<String, Option<String>> {
    let mut chosen = HashMap::new();
    for kind in [PlaceKind::Picture, PlaceKind::Sound] {
        let fitting = media.iter().filter(|(_, media)| fits(kind, *media));
        let mut fitting: Vec<_> = fitting.collect();
        let is_music = |it: &&(String, MediaKind)| it.1 == MediaKind::Audio;
        if kind == PlaceKind::Sound && fitting.iter().any(is_music) {
            fitting.retain(is_music);
        }
        let places = places.iter().filter(|place| place.kind == kind);
        for (index, place) in places.enumerate() {
            let media = fitting.get(index % fitting.len().max(1));
            chosen.insert(place.id.clone(), media.map(|(id, _)| id.clone()));
        }
    }
    chosen
}

impl FilmPage {
    pub fn new(
        models: Models,
        template: TemplateInfo,
        close: Close,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        let film = template.film.clone().unwrap_or_default();
        let board = models.session.read(cx).kept_board();
        let media: Vec<_> = board
            .iter()
            .flat_map(|board| board.project.media.iter())
            .map(|media| (media.id.clone(), media.kind))
            .collect();
        let texts = film.places.iter().filter(|it| it.kind == PlaceKind::Text);
        let texts = texts.map(|place| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Words")
                    .default_value(without_marks(&place.shown))
            });
            (place.id.clone(), input)
        });
        Self {
            media: first_choice(&film.places, &media),
            texts: texts.collect(),
            models,
            template,
            is_using: false,
            close,
            scroll: ScrollHandle::new(),
        }
    }

    fn places(&self, kind: PlaceKind) -> impl Iterator<Item = &FilmPlace> {
        let film = self.template.film.iter();
        film.flat_map(|film| &film.places)
            .filter(move |place| place.kind == kind)
    }

    fn time(&self, frame: u64) -> String {
        let fps = self.template.film.as_ref().map_or(30, |film| film.fps);
        clock(frame as f64 / f64::from(fps.max(1)))
    }

    fn media_place(&self, number: usize, place: &FilmPlace, cx: &Context<Self>) -> AnyElement {
        let board = self.models.session.read(cx).kept_board();
        let media: Vec<_> = board
            .iter()
            .flat_map(|board| board.project.media.iter())
            .filter(|media| fits(place.kind, media.kind))
            .map(|media| (media.id.clone(), SharedString::from(media.name.clone())))
            .collect();
        let now = self.media.get(&place.id).cloned().flatten();
        let now = now.and_then(|now| media.iter().position(|(id, _)| *id == now));
        let names = std::iter::once(SharedString::from("Leave it out"));
        let names: Vec<_> = names
            .chain(media.iter().map(|(_, name)| name.clone()))
            .collect();
        let ids: Vec<_> = media.into_iter().map(|(id, _)| id).collect();
        let (this, id) = (cx.entity(), place.id.clone());
        let word = match place.kind {
            PlaceKind::Sound => "Sound",
            _ => "Clip",
        };
        let name = format!("{word} {}", number + 1);
        let select = Select::new(
            SharedString::from(format!("place-{}", place.id)),
            name.clone(),
            names,
            Some(now.map_or(0, |now| now + 1)),
            move |index, _, cx| {
                let media = index.checked_sub(1).map(|index| ids[index].clone());
                this.update(cx, |this, cx| {
                    this.media.insert(id.clone(), media);
                    cx.notify();
                });
            },
        );
        let when = format!("{}, {}", self.time(place.start), self.time(place.length));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_none()
                    .child(words(name, theme::SMALL, theme::TEXT))
                    .child(words(when, theme::SMALL, theme::TEXT_3)),
            )
            .child(div().min_w_0().child(select))
            .into_any_element()
    }

    fn put_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let of_media = self.media.iter().map(|(id, media)| FilledPlace {
            id: id.clone(),
            media: media.clone(),
            text: None,
        });
        let of_texts = self.places(PlaceKind::Text).filter_map(|place| {
            let typed = self.texts.get(&place.id)?.read(cx).value();
            Some(FilledPlace {
                id: place.id.clone(),
                media: None,
                text: Some(reworded(&place.shown, &typed)),
            })
        });
        let asked = UseFilm {
            id: self.template.id.clone(),
            places: of_media.chain(of_texts).collect(),
        };
        self.is_using = true;
        cx.notify();
        let (this, name) = (cx.entity(), self.template.name.clone());
        self.models.kits.update(cx, |kits, cx| {
            let then = move |_: &mut Kits,
                             answer: Result<_, uncut_protocol::Refusal>,
                             window: &mut Window,
                             cx: &mut Context<Kits>| {
                this.update(cx, |this, cx| {
                    this.is_using = false;
                    cx.notify();
                });
                if answer.is_ok() {
                    go_home(window, cx);
                }
                let toast = match answer {
                    Ok(_) => Toast::new(format!("{name} is on the timeline.")),
                    Err(refusal) => Toast::error(refusal.message),
                };
                window.defer(cx, move |window, cx| {
                    Popups::toast(toast, window, cx);
                });
            };
            kits.ask_or::<TemplatesUseFilm>(asked, then, window, cx);
        });
    }

    fn ask_to_delete(&self, window: &mut Window, cx: &mut Context<Self>) {
        let (id, kits, this) = (
            self.template.id.clone(),
            self.models.kits.clone(),
            cx.entity(),
        );
        ask_before(
            format!("Delete {}?", self.template.name),
            "Films you made with it stay as they are.",
            "Delete the template",
            move |window, cx| {
                delete_template(id, &kits, window, cx);
                this.update(cx, |this, cx| (this.close)(window, cx));
            },
            window,
            cx,
        );
    }

    fn head(&self, cx: &Context<Self>) -> AnyElement {
        let no_media = self
            .models
            .session
            .read(cx)
            .kept_board()
            .is_none_or(|board| board.project.media.is_empty());
        let needs_media = self.places(PlaceKind::Picture).next().is_some();
        let why_not = match (self.is_using, no_media && needs_media) {
            (true, _) => Some("Putting it on the timeline"),
            (_, true) => Some("Import your footage first"),
            _ => None,
        };
        let put = Button::secondary("put-film", "Put it on the timeline")
            .disabled(why_not)
            .on_press(cx.listener(|this, _, window, cx| this.put_in(window, cx)));
        let delete = Button::quiet("delete-film", "Delete…")
            .on_press(cx.listener(|this, _, window, cx| this.ask_to_delete(window, cx)));
        let description = &self.template.description;
        let description = (!description.is_empty()).then(|| {
            words(description.clone(), theme::BODY, theme::TEXT)
                .whitespace_normal()
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .children(description)
            .child(hint(about(&self.template)))
            .child(div().flex().gap(px(4.0)).child(put).child(delete))
            .into_any_element()
    }
}

impl Render for FilmPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let media_rows = |kind: PlaceKind| -> Vec<AnyElement> {
            let places = self.places(kind).enumerate();
            places
                .map(|(number, place)| self.media_place(number, place, cx))
                .collect()
        };
        let (clips, sounds) = (media_rows(PlaceKind::Picture), media_rows(PlaceKind::Sound));
        let texts = self.places(PlaceKind::Text).filter_map(|place| {
            let input = self.texts.get(&place.id)?;
            let when = words(self.time(place.start), theme::SMALL, theme::TEXT_3);
            let field = div()
                .id(SharedString::from(format!("text-{}", place.id)))
                .role(Role::Group)
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(div().w(px(32.0)).flex_none().child(when))
                .child(div().flex_1().min_w_0().child(TextField::new(
                    format!("Words at {}", self.time(place.start)),
                    input,
                )));
            Some(field.into_any_element())
        });
        let texts: Vec<_> = texts.collect();
        let named = [("Clips", clips), ("Texts", texts), ("Sounds", sounds)];
        let groups = named.into_iter().filter(|(_, rows)| !rows.is_empty());
        let groups = groups.map(|(name, rows)| group(name, None, rows));
        let content: Vec<_> = std::iter::once(self.head(cx)).chain(groups).collect();
        let this = cx.weak_entity();
        let leave = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| (this.close)(window, cx)).ok();
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(back(self.template.name.clone(), leave, None))
            .child(page("Template", &self.scroll, content))
    }
}

struct Naming {
    kits: Entity<Kits>,
    name: Entity<InputState>,
    description: Entity<InputState>,
    is_saving: bool,
}

/// Asks what the template is called, then keeps the open edit as one.
pub fn ask_for_name(kits: &Entity<Kits>, window: &mut Window, cx: &mut App) {
    let kits = kits.clone();
    let view = cx.new(|cx| {
        let mut line =
            |hint: &'static str| {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
                cx.subscribe_in(&input, window, |this: &mut Naming, _, event, window, cx| {
                    match event {
                        InputEvent::PressEnter { .. } => this.save(window, cx),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                })
                .detach();
                input
            };
        Naming {
            kits,
            name: line("Weekly update"),
            description: line("What it is for"),
            is_saving: false,
        }
    });
    let name = view.read(cx).name.clone();
    Popups::open_sheet(view.into(), window, cx);
    window.defer(cx, move |window, cx| {
        name.update(cx, |name, cx| name.focus(window, cx));
    });
}

impl Naming {
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.read(cx).value().trim().to_string();
        if name.is_empty() || self.is_saving {
            return;
        }
        self.is_saving = true;
        cx.notify();
        let description = self.description.read(cx).value().trim().to_string();
        let this = cx.entity();
        self.kits.update(cx, |kits, cx| {
            let then = move |kits: &mut Kits,
                             answer: Result<Vec<TemplateInfo>, uncut_protocol::Refusal>,
                             window: &mut Window,
                             cx: &mut Context<Kits>| {
                this.update(cx, |this, cx| {
                    this.is_saving = false;
                    cx.notify();
                });
                match answer {
                    Ok(all) => {
                        kits.take_templates(all, cx);
                        window.defer(cx, Popups::close_sheet);
                    }
                    Err(refusal) => crate::kits::complain(&refusal, window, cx),
                }
            };
            kits.ask_or::<TemplatesSaveFilm>(SaveFilm { name, description }, then, window, cx);
        });
    }
}

impl Render for Naming {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = "The template keeps the cut, texts, graphics, effects and sound settings. Your footage stays out: each clip and text becomes a place to fill.";
        let content = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(words(text, theme::BODY, theme::TEXT_2).whitespace_normal())
            .child(TextField::new("Name of the template", &self.name))
            .child(TextField::new("What it is for", &self.description));
        let has_name = !self.name.read(cx).value().trim().is_empty();
        let why_not = match (has_name, self.is_saving) {
            (false, _) => Some("Give it a name first"),
            (_, true) => Some("Saving it"),
            _ => None,
        };
        let cancel = Button::secondary("cancel", "Cancel")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let save = Button::primary("save-template", "Save the template")
            .disabled(why_not)
            .on_press(cx.listener(|this, _, window, cx| this.save(window, cx)));
        let buttons = vec![cancel.into_any_element(), save.into_any_element()];
        sheet("Save this edit as a template", 460.0, content, buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_fill_the_places_in_their_order_and_start_again() {
        let place = |id: &str, kind| FilmPlace {
            id: id.to_string(),
            kind,
            shown: String::new(),
            start: 0,
            length: 30,
        };
        let places = [
            place("a", PlaceKind::Picture),
            place("b", PlaceKind::Picture),
            place("c", PlaceKind::Picture),
            place("m", PlaceKind::Sound),
        ];
        let media = [
            ("song".to_string(), MediaKind::Audio),
            ("one".to_string(), MediaKind::Video),
            ("two".to_string(), MediaKind::Image),
        ];
        let chosen = first_choice(&places, &media);
        let of = |id: &str| chosen[id].as_deref();
        assert_eq!(
            [of("a"), of("b"), of("c")],
            [Some("one"), Some("two"), Some("one")]
        );
        assert_eq!(of("m"), Some("song"));
        assert_eq!(first_choice(&places, &[])["a"], None);
    }
}
