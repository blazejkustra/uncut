//! The library's Brand: the project's kit, the skills of its agents, and templates.

mod editor;
mod kits;
mod pieces;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, px,
};

use self::kits::KitPage;
use crate::desk::Models;
use crate::parts::Segments;

const SIDE: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Kits,
}

impl Shelf {
    const ALL: [Self; 1] = [Self::Kits];

    fn name(self) -> &'static str {
        match self {
            Self::Kits => "Kits",
        }
    }
}

pub struct BrandLibrary {
    shelf: Shelf,
    kits: Entity<KitPage>,
}

impl BrandLibrary {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            shelf: Shelf::Kits,
            kits: cx.new(|cx| KitPage::new(models, window, cx)),
        }
    }

    fn shelves(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        let chosen = Shelf::ALL.iter().position(|shelf| *shelf == self.shelf);
        Segments::new(
            "shelves",
            "What to show",
            Shelf::ALL.map(|shelf| (shelf.name().into(), SharedString::default())),
            chosen.unwrap_or_default(),
            move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.shelf = Shelf::ALL[index];
                    cx.notify();
                });
            },
        )
    }
}

impl Render for BrandLibrary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.shelf {
            Shelf::Kits => self.kits.clone().into_any_element(),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .px(px(SIDE))
                    .pt(px(4.0))
                    .pb(px(10.0))
                    .child(self.shelves(cx)),
            )
            .child(body)
    }
}
