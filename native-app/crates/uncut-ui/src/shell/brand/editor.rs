//! One brand kit: its logos, colours, fonts, words and examples. Every change is saved.

use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState, TextareaState};
use uncut_protocol::{
    AddBrandFile, BrandAddFile, BrandColour, BrandDeleteKit, BrandFile, BrandFileKind, BrandImport,
    BrandKit, ImportBrand, LogoSlot, SaveKit, WhichBrand,
};

use super::pieces::{ask_before, back, choose_paths, group, hint, page, paper, picture};
use crate::assets::Icon;
use crate::desk::Models;
use crate::kits::{ReadAgain, apply_kit};
use crate::menus::{Ask, ask_panel};
use crate::parts::{
    Button, Change, ColourField, Entry, Item, Named, NumberField, Paint, Popups, Press, Select,
    TextField, icon, parse_hex, ring, words,
};
use crate::session::Session;
use crate::shell::chat::place_of;
use crate::theme;

const SAVED_AFTER: Duration = Duration::from_millis(400);
const LOGO: f32 = 56.0;
const COLOUR_ROLES: [&str; 5] = ["Accent", "Text", "Background", "Muted", "Second"];
const FONT_ROLES: [&str; 4] = ["Headline", "Body", "Captions", "Mono"];
const PLAIN_WEIGHT: u16 = 400;
const NEW_COLOURS: [&str; 6] = [
    "#4a9eff", "#111111", "#ffffff", "#ff5a1f", "#4cc38a", "#c08ae6",
];

type Close = Box<dyn Fn(&mut Window, &mut App)>;

pub struct KitEditor {
    models: Models,
    kit: BrandKit,
    name: Entity<InputState>,
    source: Entity<InputState>,
    family: Entity<InputState>,
    words: Words,
    reading: Option<SharedString>,
    saving: Option<Task<()>>,
    close: Close,
    scroll: ScrollHandle,
}

struct Words {
    about: Entity<TextareaState>,
    tone: Entity<TextareaState>,
    taglines: Entity<TextareaState>,
    dos: Entity<TextareaState>,
    donts: Entity<TextareaState>,
    urls: Entity<TextareaState>,
}

fn lines(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

impl KitEditor {
    pub fn new(
        models: Models,
        kit: BrandKit,
        close: impl Fn(&mut Window, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&models.kits, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(
            &models.kits,
            window,
            |this, _, _: &ReadAgain, window, cx| {
                this.follow(window, cx);
            },
        )
        .detach();
        let line =
            |value: String, hint: &'static str, window: &mut Window, cx: &mut Context<Self>| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint)
                        .default_value(value)
                })
            };
        let name = line(kit.name.clone(), "Name of the kit", window, cx);
        let source = line(String::new(), "Website, file or folder", window, cx);
        let family = line(String::new(), "Name of a font", window, cx);
        cx.subscribe(&name, |this, name, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.kit.name = name.read(cx).value().trim().to_string();
                this.save_soon(cx);
            }
        })
        .detach();
        for input in [&source, &family] {
            cx.subscribe_in(
                input,
                window,
                |this, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } if *input == this.source => this.read(window, cx),
                    InputEvent::PressEnter { .. } => this.add_family(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            )
            .detach();
        }
        let mut paper = |value: String, hint: &'static str| {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(1, 8)
                    .placeholder(hint)
                    .default_value(value)
            });
            cx.subscribe(&input, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.take_words(cx);
                }
            })
            .detach();
            input
        };
        let words = Words {
            about: paper(
                kit.about.clone().unwrap_or_default(),
                "What it is, in a sentence",
            ),
            tone: paper(kit.tone.clone(), "Calm, precise, a little dry"),
            taglines: paper(kit.taglines.join("\n"), "One in each line"),
            dos: paper(kit.dos.join("\n"), "Short titles, lots of space"),
            donts: paper(kit.donts.join("\n"), "No exclamation marks"),
            urls: paper(kit.urls.join("\n"), "https://"),
        };
        Self {
            models,
            kit,
            name,
            source,
            family,
            words,
            reading: None,
            saving: None,
            close: Box::new(close),
            scroll: ScrollHandle::new(),
        }
    }

    /// An agent may have changed the kit. What the user is typing goes first.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kits = self.models.kits.read(cx).state();
        let mut kits = kits.into_iter().flat_map(|state| &state.kits);
        let kit = kits.find(|kit| kit.id == self.kit.id && kit.scope == self.kit.scope);
        let Some(kit) = kit.filter(|kit| self.saving.is_none() && **kit != self.kit) else {
            return;
        };
        let (now, before) = (kit.clone(), std::mem::replace(&mut self.kit, kit.clone()));
        if now.name != before.name {
            self.name
                .update(cx, |input, cx| input.set_value(now.name, window, cx));
        }
        let papers = [
            (
                &self.words.about,
                before.about.unwrap_or_default(),
                now.about.unwrap_or_default(),
            ),
            (&self.words.tone, before.tone, now.tone),
            (
                &self.words.taglines,
                before.taglines.join("\n"),
                now.taglines.join("\n"),
            ),
            (&self.words.dos, before.dos.join("\n"), now.dos.join("\n")),
            (
                &self.words.donts,
                before.donts.join("\n"),
                now.donts.join("\n"),
            ),
            (
                &self.words.urls,
                before.urls.join("\n"),
                now.urls.join("\n"),
            ),
        ];
        for (input, before, now) in papers {
            if now != before {
                input.update(cx, |input, cx| input.set_value(now, window, cx));
            }
        }
        cx.notify();
    }

    fn take_words(&mut self, cx: &mut Context<Self>) {
        let read = |input: &Entity<TextareaState>| input.read(cx).value().to_string();
        let about = read(&self.words.about).trim().to_string();
        self.kit.about = (!about.is_empty()).then_some(about);
        self.kit.tone = read(&self.words.tone).trim().to_string();
        self.kit.taglines = lines(&read(&self.words.taglines));
        self.kit.dos = lines(&read(&self.words.dos));
        self.kit.donts = lines(&read(&self.words.donts));
        self.kit.urls = lines(&read(&self.words.urls));
        self.save_soon(cx);
    }

    /// Typing and dragging are saved once they rest.
    fn save_soon(&mut self, cx: &mut Context<Self>) {
        self.saving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVED_AFTER).await;
            this.update(cx, |this, cx| this.save(cx)).ok();
        }));
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.saving = None;
        if self.kit.name.is_empty() {
            return;
        }
        let kit = self.kit.clone();
        self.models
            .kits
            .update(cx, |kits, cx| kits.save_kit(SaveKit { kit }, cx));
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving.is_some() {
            self.save(cx);
        }
        (self.close)(window, cx);
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.source.read(cx).value().trim().to_string();
        if source.is_empty() || self.reading.is_some() {
            return;
        }
        self.reading = Some(format!("Reading {source}").into());
        let input = ImportBrand {
            kit: self.kit.id.clone(),
            scope: self.kit.scope,
            source,
        };
        let this = cx.entity();
        self.models.kits.update(cx, |kits, cx| {
            kits.ask_or::<BrandImport>(
                input,
                move |_, answer, window, cx| {
                    let refused = this.update(cx, |this, cx| {
                        this.reading = None;
                        cx.notify();
                        match answer {
                            Ok(imported) => {
                                this.kit.take(&imported.files, imported.page.as_ref());
                                this.show_words(window, cx);
                                this.save(cx);
                                this.source
                                    .update(cx, |input, cx| input.set_value("", window, cx));
                                None
                            }
                            Err(refusal) => Some(refusal),
                        }
                    });
                    if let Some(refusal) = refused {
                        crate::kits::complain(&refusal, window, cx);
                    }
                },
                window,
                cx,
            );
        });
        cx.notify();
    }

    fn show_words(&self, window: &mut Window, cx: &mut Context<Self>) {
        let about = self.kit.about.clone().unwrap_or_default();
        let urls = self.kit.urls.join("\n");
        for (input, text) in [(&self.words.about, about), (&self.words.urls, urls)] {
            input.update(cx, |input, cx| input.set_value(text, window, cx));
        }
    }

    /// Copies a file into the kit, which then has it by a name of its own.
    fn add(
        &mut self,
        path: PathBuf,
        then: impl FnOnce(&mut Self, String) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = AddBrandFile {
            kit: self.kit.id.clone(),
            scope: self.kit.scope,
            path: path.display().to_string(),
        };
        let this = cx.entity();
        self.models.kits.update(cx, |kits, cx| {
            kits.ask::<BrandAddFile>(
                input,
                move |kits, added, _, cx| {
                    kits.take(added.state, cx);
                    cx.defer(move |cx| {
                        this.update(cx, |this, cx| {
                            then(this, added.name);
                            this.save(cx);
                            cx.notify();
                        });
                    });
                },
                window,
                cx,
            );
        });
    }

    fn choose_logo(&mut self, slot: LogoSlot, window: &mut Window, cx: &mut Context<Self>) {
        choose_paths(
            "Use as the logo",
            false,
            move |this: &mut Self, paths, window, cx| {
                let set = move |this: &mut Self, name| *this.kit.logo(slot) = Some(name);
                for path in paths.into_iter().take(1) {
                    this.add(path, set, window, cx);
                }
            },
            window,
            cx,
        );
    }

    fn logo(
        &self,
        slot: LogoSlot,
        name: &'static str,
        ground: gpui::Rgba,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut kit = self.kit.clone();
        let file = kit.logo(slot).take();
        let path = file.and_then(|file| self.models.kits.read(cx).file(&self.kit.id, &file));
        let is_there = path.is_some();
        let face = match path {
            Some(path) => picture(path, ground, LOGO),
            None => div()
                .h(px(LOGO))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::RADIUS_CONTROL)
                .bg(theme::RAISED)
                .child(icon(Icon::Plus, 14.0, theme::TEXT_3)),
        };
        let this = cx.entity();
        div()
            .id(name)
            .role(Role::Button)
            .aria_label(match is_there {
                true => format!("Logo {}", name.to_lowercase()),
                false => format!("Add a logo {}", name.to_lowercase()),
            })
            .tab_index(0)
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .focus_visible(ring)
            .hover(|style| style.opacity(0.85))
            .on_click(move |event, window, cx| {
                if !is_there {
                    this.update(cx, |this, cx| this.choose_logo(slot, window, cx));
                    return;
                }
                let (other, gone) = (this.clone(), this.clone());
                let entries: Vec<Entry> = vec![
                    Item::new("Choose another…", move |window, cx| {
                        other.update(cx, |this, cx| this.choose_logo(slot, window, cx));
                    })
                    .into(),
                    Item::new("Remove", move |_, cx| {
                        gone.update(cx, |this, cx| {
                            *this.kit.logo(slot) = None;
                            this.save(cx);
                            cx.notify();
                        });
                    })
                    .into(),
                ];
                Popups::menu_at(event.position(), entries, window, cx);
            })
            .child(face)
            .child(words(name, theme::SMALL, theme::TEXT_3).text_center())
            .into_any_element()
    }

    fn logos(&self, cx: &Context<Self>) -> AnyElement {
        let tiles = div()
            .flex()
            .gap(px(8.0))
            .child(self.logo(LogoSlot::Dark, "On dark", theme::STAGE, cx))
            .child(self.logo(LogoSlot::Light, "On light", theme::WHITE, cx))
            .child(self.logo(LogoSlot::Mark, "Mark", theme::ACTIVE, cx));
        group("Logos", None, [tiles.into_any_element()])
    }

    fn colour_role(&self, index: usize, cx: &Context<Self>) -> Select {
        let this = cx.entity();
        let role = self.kit.colors[index].role.clone();
        let chosen = COLOUR_ROLES
            .iter()
            .position(|name| name.eq_ignore_ascii_case(role.trim()));
        let shown = match role.trim() {
            "" => "No role".to_string(),
            role => role.to_string(),
        };
        Select::new(
            ("colour-role", index),
            "What the colour is for",
            COLOUR_ROLES,
            chosen,
            move |picked, _, cx| {
                this.update(cx, |this, cx| {
                    if let Some(colour) = this.kit.colors.get_mut(index) {
                        colour.role = COLOUR_ROLES[picked].to_lowercase();
                        this.save(cx);
                        cx.notify();
                    }
                });
            },
        )
        .otherwise(shown)
        .plain()
    }

    fn remove(
        id: impl Into<gpui::ElementId>,
        name: String,
        cx: &Context<Self>,
        run: impl Fn(&mut Self) + 'static,
    ) -> Button {
        Button::icon(id, Icon::Close, name)
            .icon_size(12.0)
            .height(theme::DENSE)
            .on_press(cx.listener(move |this, _, _, cx| {
                run(this);
                this.save(cx);
                cx.notify();
            }))
    }

    fn colour(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let own = &self.kit.colors[index];
        let now = Named {
            name: own.hex.to_uppercase().into(),
            value: own.hex.clone(),
            colour: parse_hex(&own.hex).unwrap_or(theme::DISABLED),
        };
        let this = cx.entity();
        let field = ColourField::new(
            ("colour", index),
            "Colour",
            now,
            Vec::new(),
            move |paint, _, cx| {
                let (Paint::Drag(hex) | Paint::Set(hex)) = paint else {
                    return;
                };
                this.update(cx, |this, cx| {
                    if let Some(colour) = this.kit.colors.get_mut(index) {
                        colour.hex = hex.to_lowercase();
                        this.save_soon(cx);
                    }
                });
            },
        );
        let gone = Self::remove(
            ("remove-colour", index),
            format!("Remove {}", own.hex),
            cx,
            move |this| {
                if index < this.kit.colors.len() {
                    this.kit.colors.remove(index);
                }
            },
        );
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(field)
            .child(div().flex_1())
            .child(self.colour_role(index, cx))
            .child(gone)
            .into_any_element()
    }

    fn colours(&self, cx: &Context<Self>) -> AnyElement {
        let add = Button::icon("add-colour", Icon::Plus, "Add a colour")
            .height(theme::DENSE)
            .on_press(cx.listener(|this, _, _, cx| {
                let count = this.kit.colors.len();
                let used = |hex: &&&str| this.kit.colors.iter().all(|it| it.hex != ***hex);
                let hex = NEW_COLOURS.iter().find(used);
                this.kit.colors.push(BrandColour {
                    hex: hex.unwrap_or(&NEW_COLOURS[0]).to_string(),
                    role: match count {
                        0 => "accent".to_string(),
                        _ => String::new(),
                    },
                    name: None,
                });
                this.save(cx);
                cx.notify();
            }));
        let rows: Vec<_> = (0..self.kit.colors.len())
            .map(|index| self.colour(index, cx))
            .collect();
        group("Colours", Some(add.into_any_element()), rows)
    }

    fn add_family(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let family = self.family.read(cx).value().trim().to_string();
        if family.is_empty() {
            return;
        }
        self.kit.add_font(family, None);
        self.family
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.save(cx);
        cx.notify();
    }

    fn choose_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let take =
            |this: &mut Self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>| {
                for path in paths.into_iter().take(1) {
                    this.read_font(path, window, cx);
                }
            };
        choose_paths("Add the font", false, take, window, cx);
    }

    /// Goes through the import, which reads the family out of the file.
    fn read_font(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let input = ImportBrand {
            kit: self.kit.id.clone(),
            scope: self.kit.scope,
            source: path.display().to_string(),
        };
        let this = cx.entity();
        self.models.kits.update(cx, |kits, cx| {
            kits.ask::<BrandImport>(
                input,
                move |kits, imported, _, cx| {
                    kits.take(imported.state, cx);
                    let is_font = |file: &BrandFile| file.kind == BrandFileKind::Font;
                    let fonts: Vec<_> = imported.files.into_iter().filter(is_font).collect();
                    cx.defer(move |cx| {
                        this.update(cx, |this, cx| {
                            this.kit.take(&fonts, None);
                            this.save(cx);
                            cx.notify();
                        });
                    });
                },
                window,
                cx,
            );
        });
    }

    fn font(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let font = &self.kit.fonts[index];
        let this = cx.entity();
        let role = font.role.trim().to_string();
        let is_it = |name: &str| {
            let (name, role) = (name.to_lowercase(), role.to_lowercase());
            !role.is_empty() && (name.starts_with(&role) || role.starts_with(&name))
        };
        let chosen = FONT_ROLES.iter().position(|name| is_it(name));
        let select = Select::new(
            ("font-role", index),
            "What the font is for",
            FONT_ROLES,
            chosen,
            move |picked, _, cx| {
                this.update(cx, |this, cx| {
                    if let Some(font) = this.kit.fonts.get_mut(index) {
                        font.role = FONT_ROLES[picked].to_lowercase();
                        this.save(cx);
                        cx.notify();
                    }
                });
            },
        )
        .otherwise(match role.is_empty() {
            true => "No role".to_string(),
            false => role.clone(),
        })
        .plain();
        let gone = Self::remove(
            ("remove-font", index),
            format!("Remove {}", font.family),
            cx,
            move |this| {
                if index < this.kit.fonts.len() {
                    this.kit.fonts.remove(index);
                }
            },
        );
        let family = SharedString::from(font.family.clone());
        let weight = font.weight.unwrap_or(PLAIN_WEIGHT);
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .min_h(px(theme::CONTROL))
            .child(
                words(family.clone(), theme::TITLE, theme::TEXT)
                    .font_family(family)
                    .font_weight(FontWeight(f32::from(weight)))
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .child(self.weight(index, weight, cx))
            .child(select)
            .child(gone)
            .into_any_element()
    }

    fn weight(&self, index: usize, now: u16, cx: &Context<Self>) -> NumberField {
        let this = cx.entity();
        NumberField::new(
            ("font-weight", index),
            format!("Weight of {}", self.kit.fonts[index].family),
            f64::from(now),
            now.to_string(),
            move |change, _, cx| {
                let (Change::Drag(weight) | Change::Set(weight)) = change else {
                    return;
                };
                this.update(cx, |this, cx| {
                    if let Some(font) = this.kit.fonts.get_mut(index) {
                        font.weight = Some(weight.round() as u16);
                        this.save_soon(cx);
                        cx.notify();
                    }
                });
            },
        )
        .without_label()
        .step(100.0)
        .range(100.0, 900.0)
    }

    fn fonts(&self, cx: &Context<Self>) -> AnyElement {
        let this = cx.entity();
        let add = Button::secondary("add-font", "Add a file…")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(move |_: &Press, window, cx| {
                this.update(cx, |this, cx| this.choose_font(window, cx));
            });
        let rows = (0..self.kit.fonts.len()).map(|index| self.font(index, cx));
        let mut rows: Vec<_> = rows.collect();
        rows.push(TextField::new("Name of a font", &self.family).into_any_element());
        rows.push(hint(
            "A name works on every Mac that has the font. A file travels with the project.",
        ));
        group("Fonts", Some(add.into_any_element()), rows)
    }

    fn voice(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let all = [
            ("About", &self.words.about),
            ("Tone", &self.words.tone),
            ("Taglines", &self.words.taglines),
            ("Do", &self.words.dos),
            ("Don't", &self.words.donts),
            ("Links", &self.words.urls),
        ];
        let papers = all.map(|(name, input)| paper(name, input, window, cx));
        group("Voice", None, papers)
    }

    fn examples(&self, cx: &Context<Self>) -> AnyElement {
        let add = Button::secondary("add-example", "Add…")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(cx.listener(|_, _, window, cx| {
                choose_paths(
                    "Add as an example",
                    false,
                    |this: &mut Self, paths, window, cx| {
                        for path in paths.into_iter().take(1) {
                            this.add(path, |this, name| this.kit.examples.push(name), window, cx);
                        }
                    },
                    window,
                    cx,
                );
            }));
        let rows = self.kit.examples.iter().enumerate().map(|(index, name)| {
            let gone = Self::remove(
                ("remove-example", index),
                format!("Remove {name}"),
                cx,
                move |this| {
                    if index < this.kit.examples.len() {
                        this.kit.examples.remove(index);
                    }
                },
            );
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(icon(Icon::File, 14.0, theme::TEXT_3))
                .child(
                    words(name.clone(), theme::BODY, theme::TEXT)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(gone)
                .into_any_element()
        });
        let mut rows: Vec<_> = rows.collect();
        if rows.is_empty() {
            rows.push(hint("Pictures and films that show how the brand looks."));
        }
        group("Examples", Some(add.into_any_element()), rows)
    }

    /// Asks the agent to read the style out of a film or a picture into this kit.
    fn read_style(&mut self, reference: &Path, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        let (name, id) = (self.kit.name.trim(), &self.kit.id);
        let asked = format!(
            "Make a style guide for the kit \"{name}\" ({id}) from this reference: {}",
            reference.display()
        );
        let place = place_of(&self.models, cx);
        let is_sent = self
            .models
            .talk
            .update(cx, |talk, cx| talk.send_with(&asked, Vec::new(), place, cx));
        ask_panel(Ask::WriteMessage, &self.models, cx);
        if !is_sent {
            let problem = "No agent is ready yet. Set one up in the chat.";
            let session = self.models.session.clone();
            session.update(cx, |_, cx| Session::say(problem, window, cx));
        }
    }

    fn style(&self, cx: &Context<Self>) -> AnyElement {
        let read = Button::secondary("style-from-reference", "Make from a reference…")
            .named("Make a style from a reference")
            .size(theme::SMALL)
            .height(theme::DENSE)
            .on_press(cx.listener(|_, _, window, cx| {
                let take = |this: &mut Self,
                            paths: Vec<PathBuf>,
                            window: &mut Window,
                            cx: &mut Context<Self>| {
                    if let Some(path) = paths.first() {
                        this.read_style(path, window, cx);
                    }
                };
                choose_paths("Read its style", false, take, window, cx);
            }));
        let known = self.known_style();
        let rows = known.unwrap_or_else(|| {
            let text = "An agent reads the colours, type, cuts and camera out of a film or a \
                        picture, for your next edits to follow.";
            vec![hint(text)]
        });
        group("Style", Some(read.into_any_element()), rows)
    }

    /// What an agent read out of a reference.
    fn known_style(&self) -> Option<Vec<AnyElement>> {
        let style = self.kit.style.as_ref()?;
        let facts = [
            ("Type", &style.typography),
            ("Shots", &style.shot_lengths),
            ("Cuts", &style.transitions),
            ("Camera", &style.camera),
            ("Grain", &style.grain),
        ];
        let facts = facts.into_iter().filter(|(_, text)| !text.is_empty());
        let rows = facts.map(|(name, text)| {
            div()
                .id(name)
                .role(Role::Note)
                .aria_label(format!("{name}: {text}"))
                .flex()
                .gap(px(8.0))
                .child(
                    words(name, theme::SMALL, theme::TEXT_3)
                        .w(px(52.0))
                        .flex_none(),
                )
                .child(
                    words(text.clone(), theme::SMALL, theme::TEXT_2)
                        .whitespace_normal()
                        .flex_1()
                        .min_w_0(),
                )
                .into_any_element()
        });
        let palette = style.palette.iter().filter_map(|it| parse_hex(&it.hex));
        let palette = div()
            .flex()
            .h(px(16.0))
            .rounded(theme::RADIUS_CLIP)
            .overflow_hidden()
            .children(palette.map(|colour| div().flex_1().h_full().bg(colour)));
        let palette = std::iter::once(palette.into_any_element());
        let notes = style.notes.clone().map(hint);
        Some(palette.chain(rows).chain(notes).collect())
    }

    fn bring_in(&self) -> AnyElement {
        let field = TextField::new("Website, file or folder", &self.source).into_any_element();
        let text = match &self.reading {
            Some(reading) => reading.clone(),
            None => "Press Return. What is new there comes into this kit.".into(),
        };
        group("Bring in more", None, [field, hint(text)])
    }

    fn actions(&self, cx: &Context<Self>) -> AnyElement {
        let kits = self.models.kits.read(cx);
        let is_open = self.models.session.read(cx).open().is_some();
        let is_active = kits.active().is_some_and(|kit| kit.id == self.kit.id);
        let (owner, id) = (self.models.kits.clone(), self.kit.id.clone());
        let choose =
            Button::secondary("use-kit", "Use in this project").on_press(move |_, window, cx| {
                let id = Some(id.clone());
                owner.update(cx, |kits, cx| kits.choose(id, window, cx));
            });
        let (models, kit) = (self.models.clone(), self.kit.clone());
        let apply = Button::secondary("apply-kit", "Apply to the edit")
            .on_press(move |_, window, cx| apply_kit(&models, &kit, window, cx));
        let name = TextField::new("Name of the kit", &self.name);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(10.0))
            .child(name)
            .children(match (is_open, is_active) {
                (false, _) => None,
                (true, true) => Some(apply),
                (true, false) => Some(choose),
            })
            .into_any_element()
    }

    fn more(&self, cx: &Context<Self>) -> AnyElement {
        let this = cx.entity();
        Button::icon("kit-menu", Icon::More, "More")
            .on_press(move |press, window, cx| {
                let this = this.clone();
                let delete = Item::new("Delete the kit…", move |window, cx| {
                    let (name, gone) = (this.read(cx).kit.name.clone(), this.clone());
                    ask_before(
                        format!("Delete {name}?"),
                        "Its logos and fonts go with it. Texts in your projects keep their colours.",
                        "Delete the kit",
                        move |window, cx| gone.update(cx, |this, cx| this.delete(window, cx)),
                        window,
                        cx,
                    );
                });
                Popups::menu_under_right(press, vec![delete.danger().into()], window, cx);
            })
            .into_any_element()
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saving = None;
        let which = WhichBrand {
            id: self.kit.id.clone(),
            scope: self.kit.scope,
        };
        self.models.kits.update(cx, |kits, cx| {
            kits.change::<BrandDeleteKit>(which, window, cx);
        });
        (self.close)(window, cx);
    }
}

impl Render for KitEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let leave = move |window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.leave(window, cx));
        };
        let title = match self.kit.name.is_empty() {
            true => "Kit".to_string(),
            false => self.kit.name.clone(),
        };
        let parts = [
            Some(self.actions(cx)),
            Some(self.logos(cx)),
            Some(self.colours(cx)),
            Some(self.fonts(cx)),
            Some(self.voice(window, cx)),
            Some(self.examples(cx)),
            Some(self.style(cx)),
            Some(self.bring_in()),
        ];
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(back(title, leave, Some(self.more(cx))))
            .child(page("Kit", &self.scroll, parts.into_iter().flatten()))
    }
}
