//! The logos of a kit, one for each ground. A picture dropped on a tile becomes its logo.

use std::path::{Path, PathBuf};

use gpui::{
    AnyElement, App, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement as _,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_protocol::LogoSlot;

use super::editor::KitEditor;
use super::pieces::{choose_paths, group, picture};
use crate::assets::Icon;
use crate::away;
use crate::parts::{Entry, Item, Popups, Toast, icon, ring, words};
use crate::theme;

const LOGO: f32 = 56.0;
const PICTURES: [&str; 6] = ["svg", "png", "jpg", "jpeg", "webp", "gif"];

fn is_picture(path: &Path) -> bool {
    let ending = path.extension().and_then(|ending| ending.to_str());
    ending.is_some_and(|ending| PICTURES.contains(&&*ending.to_ascii_lowercase()))
}

fn drop_logo(
    editor: &Entity<KitEditor>,
    slot: LogoSlot,
    dropped: &ExternalPaths,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(path) = dropped.paths().iter().find(|path| is_picture(path)) else {
        let text = "A logo is an SVG, PNG, JPEG, WebP or GIF file.";
        Popups::toast(Toast::error(text), window, cx);
        return;
    };
    let editor = editor.clone();
    away::bring(vec![path.clone()], window, cx, move |paths, window, cx| {
        for path in paths {
            editor.update(cx, |editor, cx| editor.set_logo(slot, path, window, cx));
        }
    });
}

impl KitEditor {
    fn set_logo(
        &mut self,
        slot: LogoSlot,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let set = move |this: &mut Self, name| *this.kit.logo(slot) = Some(name);
        self.add(path, set, window, cx);
    }

    fn choose_logo(&mut self, slot: LogoSlot, window: &mut Window, cx: &mut Context<Self>) {
        choose_paths(
            "Use as the logo",
            false,
            move |this: &mut Self, paths, window, cx| {
                if let Some(path) = paths.into_iter().next() {
                    this.set_logo(slot, path, window, cx);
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
        let editor = this.clone();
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
            .drag_over::<ExternalPaths>(|style, _, _, _| style.bg(theme::HOVER))
            .on_drop(move |dropped: &ExternalPaths, window, cx| {
                cx.stop_propagation();
                drop_logo(&editor, slot, dropped, window, cx);
            })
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

    pub(super) fn logos(&self, cx: &Context<Self>) -> AnyElement {
        let tiles = div()
            .flex()
            .gap(px(8.0))
            .child(self.logo(LogoSlot::Dark, "On dark", theme::STAGE, cx))
            .child(self.logo(LogoSlot::Light, "On light", theme::WHITE, cx))
            .child(self.logo(LogoSlot::Mark, "Mark", theme::ACTIVE, cx));
        group("Logos", None, [tiles.into_any_element()])
    }
}
