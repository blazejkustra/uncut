//! The library's Brand: the project's kit, the skills of its agents, and templates.

mod connect;
mod editor;
mod film;
mod kits;
mod list;
pub mod piece;
mod pieces;
pub mod trust;
mod writing;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, SharedString,
    Styled as _, Window, div, px,
};

use self::kits::KitPage;
use self::list::ListPage;
use self::piece::Kind;
use crate::desk::Models;
use crate::parts::Segments;

const SIDE: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shelf {
    Kits,
    Skills,
    Templates,
}

impl Shelf {
    const ALL: [Self; 3] = [Self::Kits, Self::Skills, Self::Templates];

    fn name(self) -> &'static str {
        match self {
            Self::Kits => "Kits",
            Self::Skills => "Skills",
            Self::Templates => "Templates",
        }
    }
}

pub struct BrandLibrary {
    shelf: Shelf,
    kits: Entity<KitPage>,
    skills: Entity<ListPage>,
    templates: Entity<ListPage>,
}

impl BrandLibrary {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            shelf: Shelf::Kits,
            skills: cx.new(|cx| ListPage::new(models.clone(), Kind::Skill, cx)),
            templates: cx.new(|cx| ListPage::new(models.clone(), Kind::Template, cx)),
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
            Shelf::Skills => self.skills.clone().into_any_element(),
            Shelf::Templates => self.templates.clone().into_any_element(),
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
