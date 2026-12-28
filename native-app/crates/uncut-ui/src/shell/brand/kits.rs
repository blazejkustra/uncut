//! The project's kit and all kits there are.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_protocol::{
    BrandDeleteKit, BrandImport, BrandImported, BrandKit, BrandSaveKit, BrandScope, ImportBrand,
    SaveKit, WhichBrand,
};

use super::editor::KitEditor;
use super::pieces::{ask_before, choose_paths, group, hint, page, picture};
use crate::assets::Icon;
use crate::desk::Models;
use crate::kits::{Kits, apply_kit, complain, plan_of_kit, scope_name, use_kit};
use crate::parts::{
    Button, Entry, Item, Notice, Popups, Select, TextField, icon, parse_hex, ring, words,
};
use crate::theme;

const TILE: (f32, f32) = (72.0, 44.0);
const MOST_COLOURS: usize = 6;
pub const WHAT_A_KIT_DOES: &str = "Titles, captions and graphics take the kit's colours and fonts. One undo brings the old ones back.";

pub struct KitPage {
    models: Models,
    source: Entity<InputState>,
    /// What is being read now.
    reading: Option<SharedString>,
    open: Option<Entity<KitEditor>>,
    scroll: ScrollHandle,
}

/// What a kit read from there is called.
fn name_from(source: &str) -> String {
    let bare = source.trim().trim_end_matches('/');
    let is_path = bare.starts_with(['/', '~', '.']);
    let last = bare.rsplit('/').next().unwrap_or(bare);
    let word = match is_path {
        true => last.split('.').next().unwrap_or(last).to_string(),
        false => {
            let host = bare.split("://").last().unwrap_or(bare);
            let host = host.split('/').next().unwrap_or(host);
            let host = host.trim_start_matches("www.");
            host.split('.').next().unwrap_or(host).to_string()
        }
    };
    let mut letters = word.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    let name = first.unwrap_or_default() + letters.as_str();
    match name.is_empty() {
        true => "My kit".to_string(),
        false => name,
    }
}

fn amounts(kit: &BrandKit) -> String {
    let count = |number: usize, one: &str, many: &str| match number {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{number} {many}")),
    };
    let logos = [&kit.logos.light, &kit.logos.dark, &kit.logos.mark];
    let logos = logos.into_iter().flatten().count();
    let parts = [
        count(logos, "logo", "logos"),
        count(kit.colors.len(), "colour", "colours"),
        count(kit.fonts.len(), "font", "fonts"),
    ];
    let parts: Vec<_> = parts.into_iter().flatten().collect();
    match parts.is_empty() {
        true => "Empty".to_string(),
        false => parts.join(", "),
    }
}

/// For a kit that the project uses already, and that changed since.
pub fn apply_button(models: &Models, kit: &BrandKit, cx: &App) -> Button {
    let why_not = plan_of_kit(models, kit, cx).and_then(Result::err);
    let (models, kit) = (models.clone(), kit.clone());
    Button::secondary("apply-kit", "Apply to the edit")
        .disabled(why_not.map(SharedString::from))
        .on_press(move |_, window, cx| apply_kit(&models, &kit, window, cx))
}

/// The logo on the ground it is made for, else the colours.
fn face(kit: &BrandKit, kits: &Kits) -> AnyElement {
    let logos = [
        (&kit.logos.dark, theme::STAGE),
        (&kit.logos.light, theme::WHITE),
        (&kit.logos.mark, theme::ACTIVE),
    ];
    let mut logos = logos
        .into_iter()
        .filter_map(|(name, ground)| Some((kits.file(&kit.id, name.as_ref()?)?, ground)));
    let (width, height) = TILE;
    if let Some((path, ground)) = logos.next() {
        return picture(path, ground, height)
            .w(px(width))
            .flex_none()
            .into_any_element();
    }
    let colours = kit.colors.iter().take(MOST_COLOURS);
    let bands = colours.filter_map(|colour| parse_hex(&colour.hex));
    div()
        .w(px(width))
        .h(px(height))
        .flex_none()
        .flex()
        .overflow_hidden()
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::RAISED)
        .children(bands.map(|colour| div().h_full().flex_1().bg(colour)))
        .into_any_element()
}

impl KitPage {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.kits, |_, _, cx| cx.notify()).detach();
        let source =
            cx.new(|cx| InputState::new(window, cx).placeholder("Website, or a file or folder"));
        cx.subscribe_in(&source, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter { .. } => this.make(window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        })
        .detach();
        Self {
            models,
            source,
            reading: None,
            open: None,
            scroll: ScrollHandle::new(),
        }
    }

    fn typed(&self, cx: &App) -> String {
        self.source.read(cx).value().trim().to_string()
    }

    fn make(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.typed(cx);
        if !source.is_empty() && self.reading.is_none() {
            self.make_from(source, window, cx);
        }
    }

    /// A new kit with what a website, a file or a folder has of a brand.
    fn make_from(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        let name = name_from(&source);
        let kits = self.models.kits.clone();
        let kit = BrandKit {
            id: kits.read(cx).free_id(&name),
            name,
            ..BrandKit::default()
        };
        self.reading = Some(format!("Reading {source}").into());
        cx.notify();
        let page = cx.entity();
        kits.update(cx, |kits, cx| {
            let input = SaveKit { kit: kit.clone() };
            kits.ask_or::<BrandSaveKit>(
                input,
                move |kits, answer, window, cx| match answer {
                    Ok(state) => {
                        kits.take(state, cx);
                        Self::fill(page, kits, kit, source, window, cx);
                    }
                    Err(refusal) => {
                        page.update(cx, |page, cx| page.end_reading(cx));
                        complain(&refusal, window, cx);
                    }
                },
                window,
                cx,
            );
        });
    }

    fn end_reading(&mut self, cx: &mut Context<Self>) {
        self.reading = None;
        cx.notify();
    }

    /// A kit for which nothing was found goes again.
    fn fill(
        page: Entity<Self>,
        kits: &mut Kits,
        mut kit: BrandKit,
        source: String,
        window: &mut Window,
        cx: &mut Context<Kits>,
    ) {
        let input = ImportBrand {
            kit: kit.id.clone(),
            scope: kit.scope,
            source,
        };
        let then = move |kits: &mut Kits,
                         answer: Result<BrandImported, _>,
                         window: &mut Window,
                         cx: &mut Context<Kits>| match answer {
            Ok(imported) => {
                kit.take(&imported.files, imported.page.as_ref());
                let id = kit.id.clone();
                kits.change::<BrandSaveKit>(SaveKit { kit: kit.clone() }, window, cx);
                if kits.active().is_none() {
                    kits.choose(Some(id), window, cx);
                }
                page.update(cx, |page, cx| {
                    page.source
                        .update(cx, |source, cx| source.set_value("", window, cx));
                    page.end_reading(cx);
                });
                cx.defer_in(window, move |_, window, cx| {
                    page.update(cx, |page, cx| page.show(kit, window, cx));
                });
            }
            Err(refusal) => {
                page.update(cx, |page, cx| page.end_reading(cx));
                complain(&refusal, window, cx);
                let which = WhichBrand {
                    id: kit.id,
                    scope: kit.scope,
                };
                kits.change::<BrandDeleteKit>(which, window, cx);
            }
        };
        kits.ask_or::<BrandImport>(input, then, window, cx);
    }

    fn make_empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kits = self.models.kits.clone();
        let kit = BrandKit {
            id: kits.read(cx).free_id("kit"),
            name: "New kit".to_string(),
            ..BrandKit::default()
        };
        let shown = kit.clone();
        kits.update(cx, |kits, cx| {
            kits.change::<BrandSaveKit>(SaveKit { kit }, window, cx);
        });
        self.show(shown, window, cx);
    }

    fn show(&mut self, kit: BrandKit, window: &mut Window, cx: &mut Context<Self>) {
        let models = self.models.clone();
        let page = cx.weak_entity();
        let close = move |_: &mut Window, cx: &mut App| {
            page.update(cx, |page, cx| {
                page.open = None;
                cx.notify();
            })
            .ok();
        };
        self.open = Some(cx.new(|cx| KitEditor::new(models, kit, close, window, cx)));
        cx.notify();
    }

    fn of_project(&self, cx: &Context<Self>) -> AnyElement {
        let models = self.models.clone();
        let kits = self.models.kits.read(cx);
        let state = kits.state();
        let known = state.iter().flat_map(|state| state.kits.iter());
        let known: Vec<BrandKit> = known.cloned().collect();
        let active = kits.active().cloned();
        let place = active.as_ref();
        let place = place.and_then(|kit| known.iter().position(|it| it.id == kit.id));
        let chosen = place.map_or(0, |place| place + 1);
        let names = known.iter().map(|kit| SharedString::from(kit.name.clone()));
        let names: Vec<_> = std::iter::once("None".into()).chain(names).collect();
        let owner = models.clone();
        let select = Select::new(
            "kit-of-project",
            "Kit of this project",
            names,
            Some(chosen),
            move |index, window, cx| {
                let kit = index.checked_sub(1).and_then(|index| known.get(index));
                match kit {
                    Some(kit) => use_kit(&owner, kit, window, cx),
                    None => {
                        let kits = owner.kits.clone();
                        kits.update(cx, |kits, cx| kits.choose(None, window, cx));
                    }
                }
            },
        );
        let row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(words("This project uses", theme::BODY, theme::TEXT))
            .child(select)
            .into_any_element();
        let apply = active.map(|kit| {
            div()
                .flex()
                .child(apply_button(&models, &kit, cx))
                .into_any_element()
        });
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(row)
            .child(hint(WHAT_A_KIT_DOES))
            .children(apply)
            .into_any_element()
    }

    fn new_kit(&self, cx: &Context<Self>) -> AnyElement {
        let this = cx.entity();
        let nothing_typed = self.typed(cx).is_empty();
        let why_not = match (&self.reading, nothing_typed) {
            (Some(reading), _) => Some(reading.clone()),
            (None, true) => Some("Give an address or a path first".into()),
            (None, false) => None,
        };
        let make = Button::secondary("make-kit", "Make a kit")
            .disabled(why_not)
            .on_press(cx.listener(|this, _, window, cx| this.make(window, cx)));
        let more = Button::quiet("other-ways", "Other ways")
            .chevron()
            .on_press(move |press, window, cx| {
                let (files, empty) = (this.clone(), this.clone());
                let entries = vec![
                    Item::new("Choose a file or a folder…", move |window, cx| {
                        files.update(cx, |_, cx| {
                            choose_paths("Read", true, Self::make_from_paths, window, cx);
                        });
                    })
                    .into(),
                    Item::new("Start with an empty kit", move |window, cx| {
                        empty.update(cx, |this, cx| this.make_empty(window, cx));
                    })
                    .into(),
                ];
                Popups::menu_under(press, entries, window, cx);
            });
        let buttons = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(make)
            .child(more)
            .into_any_element();
        let content = [
            TextField::new("Website, file or folder", &self.source).into_any_element(),
            match &self.reading {
                Some(reading) => hint(reading.clone()),
                None => hint("Uncut takes the logos, colours, fonts and words it finds there."),
            },
            buttons,
        ];
        group("New kit", None, content)
    }

    fn make_from_paths(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = paths.first().map(|path| path.display().to_string());
        if let Some(source) = first {
            self.make_from(source, window, cx);
        }
    }

    fn menu(&self, kit: &BrandKit, cx: &Context<Self>) -> Vec<Entry> {
        let kits = self.models.kits.clone();
        let is_active = kits.read(cx).active().is_some_and(|it| it.id == kit.id);
        let (models, copy, gone) = (self.models.clone(), kits.clone(), kits);
        let (used, copied, name) = (kit.clone(), kit.clone(), kit.name.clone());
        let which = WhichBrand {
            id: kit.id.clone(),
            scope: kit.scope,
        };
        let other = match kit.scope {
            BrandScope::Global => ("Copy into this project", BrandScope::Project),
            BrandScope::Project => ("Copy to this Mac", BrandScope::Global),
        };
        vec![
            Item::new("Use in this project", move |window, cx| {
                if !is_active {
                    use_kit(&models, &used, window, cx);
                    return;
                }
                let kits = models.kits.clone();
                kits.update(cx, |kits, cx| kits.choose(None, window, cx));
            })
            .checked(is_active)
            .into(),
            Item::new(other.0, move |window, cx| {
                let kit = BrandKit {
                    scope: other.1,
                    ..copied.clone()
                };
                copy.update(cx, |kits, cx| {
                    kits.change::<BrandSaveKit>(SaveKit { kit }, window, cx);
                });
            })
            .into(),
            Entry::Line,
            Item::new("Delete…", move |window, cx| {
                let (gone, which) = (gone.clone(), which.clone());
                ask_before(
                    format!("Delete {name}?"),
                    "Its logos and fonts go with it. Texts in your projects keep their colours.",
                    "Delete the kit",
                    move |window, cx| {
                        gone.update(cx, |kits, cx| {
                            kits.change::<BrandDeleteKit>(which, window, cx);
                        });
                    },
                    window,
                    cx,
                );
            })
            .danger()
            .into(),
        ]
    }

    fn row(&self, kit: &BrandKit, cx: &Context<Self>) -> AnyElement {
        let kits = self.models.kits.read(cx);
        let is_active = kits.active().is_some_and(|active| active.id == kit.id);
        let about = match kit.scope {
            BrandScope::Global => amounts(kit),
            BrandScope::Project => format!("{}. {}", amounts(kit), scope_name(kit.scope)),
        };
        let mark = is_active.then(|| icon(Icon::Check, 14.0, theme::TEXT));
        let (opened, menued) = (kit.clone(), kit.clone());
        div()
            .id(SharedString::from(format!("kit-{}", kit.id)))
            .role(Role::ListItem)
            .aria_label(format!("{}, {about}", kit.name))
            .tab_index(0)
            .mx(px(-8.0))
            .p(px(8.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .rounded(theme::RADIUS_ROW)
            .cursor_pointer()
            .focus_visible(ring)
            .hover(|style| style.bg(theme::HOVER))
            .when(is_active, |it| it.bg(theme::RAISED))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show(opened.clone(), window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let entries = this.menu(&menued, cx);
                    Popups::menu_of("Kit", event.position, entries, window, cx);
                }),
            )
            .child(face(kit, kits))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(words(kit.name.clone(), theme::BODY, theme::TEXT).truncate())
                    .child(words(about, theme::SMALL, theme::TEXT_3).truncate()),
            )
            .children(mark)
            .into_any_element()
    }

    fn list(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let kits = self.models.kits.read(cx);
        let all = kits.state().map(|state| &state.kits[..]).unwrap_or(&[]);
        let rows: Vec<_> = all.iter().map(|kit| self.row(kit, cx)).collect();
        (!rows.is_empty()).then(|| group("Kits", None, rows))
    }
}

impl Render for KitPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(editor) = &self.open {
            return editor.clone().into_any_element();
        }
        let kits = self.models.kits.read(cx);
        let refused = kits
            .refused()
            .map(|why| Notice::new("refused", why.clone()).into_any_element());
        let is_open = self.models.session.read(cx).open().is_some();
        let has_kits = kits.state().is_some_and(|state| !state.kits.is_empty());
        let project = (is_open && has_kits).then(|| self.of_project(cx));
        let parts = [refused, project, self.list(cx), Some(self.new_kit(cx))];
        page("Kits", &self.scroll, parts.into_iter().flatten())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kit_is_named_after_where_it_comes_from() {
        assert_eq!(name_from("https://www.acme.com/about"), "Acme");
        assert_eq!(name_from("linear.app"), "Linear");
        assert_eq!(name_from("~/Downloads/press kit/"), "Press kit");
        assert_eq!(name_from("/tmp/logo.svg"), "Logo");
    }
}
