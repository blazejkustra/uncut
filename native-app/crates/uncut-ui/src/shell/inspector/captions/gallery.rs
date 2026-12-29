//! The styles of captions, each drawn by the renderer that draws the captions.

use std::collections::HashMap;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Render, RenderImage, Role, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledImage as _, Task, Window, div, img, px,
};
use uncut_core::captions::{CAPTION_STYLES, CaptionStyle};
use uncut_model::{Id, Theme};

use crate::desk::Models;
use crate::parts::{ring, words};
use crate::pictures::picture;
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::plan::{for_all, style_captions};
use crate::values::{Keep, apply};

const TILE: f32 = 44.0;

pub struct Gallery {
    models: Models,
    ids: Vec<Id>,
    chosen: Option<String>,
    locked: Option<String>,
    pictures: HashMap<&'static str, Arc<RenderImage>>,
    /// The theme the pictures were made with.
    made_with: Option<Option<Theme>>,
    making: Option<Task<()>>,
}

impl Gallery {
    pub fn new(models: Models) -> Self {
        Self {
            models,
            ids: Vec::new(),
            chosen: None,
            locked: None,
            pictures: HashMap::new(),
            made_with: None,
            making: None,
        }
    }

    pub fn show(
        &mut self,
        board: &Board,
        ids: Vec<Id>,
        chosen: Option<String>,
        locked: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let theme = &board.project.theme;
        if self.made_with.as_ref() != Some(theme) {
            self.made_with = Some(theme.clone());
            self.make(theme.clone(), cx);
        }
        if (&self.ids, &self.chosen, &self.locked) != (&ids, &chosen, &locked) {
            (self.ids, self.chosen, self.locked) = (ids, chosen, locked);
            cx.notify();
        }
    }

    fn make(&mut self, theme: Option<Theme>, cx: &mut Context<Self>) {
        let artwork = self.models.pictures.read(cx).artwork();
        let made = cx.background_spawn(async move { artwork.caption_styles(theme.as_ref()) });
        self.making = Some(cx.spawn(async move |this, cx| {
            let made = made.await;
            this.update(cx, |this, cx| {
                let pictures = made
                    .into_iter()
                    .filter_map(|(id, pixels)| Some((id, picture(pixels)?)));
                let before = std::mem::replace(&mut this.pictures, pictures.collect());
                for image in before.into_values() {
                    cx.drop_image(image, None);
                }
                this.making = None;
                cx.notify();
            })
            .ok();
        }));
    }

    fn tile(&self, style: &'static CaptionStyle) -> AnyElement {
        let is_chosen = self.chosen.as_deref() == Some(style.id);
        let is_locked = self.locked.is_some();
        let sample = match self.pictures.get(style.id) {
            Some(picture) => img(picture.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            None => div().into_any_element(),
        };
        let (models, ids) = (self.models.clone(), self.ids.clone());
        let press = move |window: &mut Window, cx: &mut App| {
            let planned = |board: &Board, _| {
                for_all(board, &ids, |board, id| style_captions(board, id, style.id))
            };
            apply(&models, Keep::Edit, planned, window, cx);
        };
        let ink = if is_chosen {
            theme::TEXT
        } else {
            theme::TEXT_2
        };
        div()
            .id(SharedString::from(style.id))
            .role(Role::RadioButton)
            .aria_label(style.name)
            .aria_toggled(is_chosen.into())
            .tab_index(0)
            .flex_1()
            .min_w_0()
            .rounded(theme::RADIUS_CONTROL)
            .focus_visible(ring)
            .when(is_locked, |it| it.opacity(0.4).cursor_not_allowed())
            .when(!is_locked, |it| {
                it.cursor_pointer()
                    .on_click(move |_, window, cx| press(window, cx))
            })
            .child(
                div()
                    .h(px(TILE))
                    .flex()
                    .rounded(theme::RADIUS_CONTROL)
                    .overflow_hidden()
                    .bg(theme::RAISED)
                    .border_1()
                    .border_color(if is_chosen {
                        theme::ACCENT
                    } else {
                        theme::CLEAR
                    })
                    .when(!is_locked && !is_chosen, |it| {
                        it.hover(|style| style.border_color(theme::BORDER_STRONG))
                    })
                    .child(sample),
            )
            .child(words(style.name, theme::SMALL, ink).truncate().py(px(3.0)))
            .into_any_element()
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let rows = CAPTION_STYLES.chunks(2).map(|styles| {
            let tiles: Vec<_> = styles.iter().map(|style| self.tile(style)).collect();
            div().flex().gap(px(8.0)).children(tiles)
        });
        div()
            .id("caption-styles")
            .role(Role::RadioGroup)
            .aria_label("Caption styles")
            .w_full()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(rows.collect::<Vec<_>>())
    }
}
