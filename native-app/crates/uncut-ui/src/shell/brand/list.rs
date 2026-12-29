//! The lists of skills and of templates.

use gpui::AppContext as _;
use gpui::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use uncut_protocol::{BrandScope, TemplateInfo};

use super::film::{self, FilmPage};
use super::piece::{Kind, Piece};
use super::pieces::{group, hint, page};
use super::writing::{Writing, open_menu_of};
use crate::assets::Icon;
use crate::desk::Models;
use crate::kits::ToChat;
use crate::parts::{Button, Notice, ring, words};
use crate::shell::brand::piece::skill_chip;
use crate::shell::brand::trust;
use crate::theme;

enum Open {
    Piece(Entity<Writing>),
    Film(Entity<FilmPage>),
}

type OnClose = Box<dyn Fn(&mut Window, &mut gpui::App)>;

pub struct ListPage {
    models: Models,
    kind: Kind,
    open: Option<Open>,
    scroll: ScrollHandle,
}

fn two_lines(name: &str, about: &str) -> gpui::Div {
    let about = (!about.is_empty()).then(|| {
        words(about.to_string(), theme::SMALL, theme::TEXT_3)
            .whitespace_normal()
            .text_ellipsis()
            .line_clamp(2)
    });
    div()
        .flex_1()
        .min_w_0()
        .child(words(name.to_string(), theme::BODY, theme::TEXT).truncate())
        .children(about)
}

fn row(id: String, name: &str, about: &str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(SharedString::from(id))
        .role(Role::ListItem)
        .aria_label(match about.is_empty() {
            true => name.to_string(),
            false => format!("{name}, {about}"),
        })
        .tab_index(0)
        .mx(px(-8.0))
        .px(px(8.0))
        .py(px(6.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(theme::RADIUS_ROW)
        .cursor_pointer()
        .focus_visible(ring)
        .hover(|style| style.bg(theme::HOVER))
        .child(two_lines(name, about))
}

impl ListPage {
    pub fn new(models: Models, kind: Kind, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.kits, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        Self {
            models,
            kind,
            open: None,
            scroll: ScrollHandle::new(),
        }
    }

    fn close(cx: &Context<Self>) -> OnClose {
        let this = cx.weak_entity();
        Box::new(move |_, cx| {
            this.update(cx, |this, cx| {
                this.open = None;
                cx.notify();
            })
            .ok();
        })
    }

    fn show(&mut self, piece: Piece, window: &mut Window, cx: &mut Context<Self>) {
        let (models, close) = (self.models.clone(), Self::close(cx));
        let view = cx.new(|cx| Writing::new(models, piece, close, window, cx));
        self.open = Some(Open::Piece(view));
        cx.notify();
    }

    fn show_film(&mut self, template: TemplateInfo, window: &mut Window, cx: &mut Context<Self>) {
        let (models, close) = (self.models.clone(), Self::close(cx));
        let view = cx.new(|cx| FilmPage::new(models, template, close, window, cx));
        self.open = Some(Open::Film(view));
        cx.notify();
    }

    fn write_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let word = self.kind.word();
        let piece = Piece {
            kind: self.kind,
            id: self.models.kits.read(cx).free_id(word),
            name: String::new(),
            description: String::new(),
            body: String::new(),
            scope: BrandScope::Global,
            owner: None,
        };
        self.show(piece, window, cx);
    }

    fn pieces(&self, cx: &Context<Self>) -> Vec<Piece> {
        let kits = self.models.kits.read(cx);
        match self.kind {
            Kind::Skill => {
                let skills = kits.state().map(|state| &state.skills[..]);
                skills.unwrap_or(&[]).iter().map(Piece::from).collect()
            }
            Kind::Template => {
                let briefs = kits.templates().iter();
                let briefs = briefs.filter(|template| template.film.is_none());
                briefs.map(Piece::from).collect()
            }
        }
    }

    fn piece_row(&self, piece: Piece, cx: &Context<Self>) -> AnyElement {
        let (opened, menued) = (piece.clone(), piece.clone());
        let id = format!("{}-{}", piece.kind.word(), piece.id);
        row(id, &piece.name, &piece.description)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show(opened.clone(), window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    open_menu_of(&menued, &this.models.kits, event.position, window, cx);
                }),
            )
            .into_any_element()
    }

    /// The user's own first, then those of each that brings some.
    fn groups(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let (own, others): (Vec<_>, Vec<_>) = self.pieces(cx).into_iter().partition(Piece::is_own);
        let mut owners: Vec<String> = Vec::new();
        for owner in others.iter().filter_map(|piece| piece.owner.clone()) {
            if !owners.contains(&owner) {
                owners.push(owner);
            }
        }
        let mut groups = Vec::new();
        let new = Button::icon(
            "write-new",
            Icon::Plus,
            format!("Write a {}", self.kind.word()),
        )
        .height(theme::DENSE)
        .on_press(cx.listener(|this, _, window, cx| this.write_new(window, cx)));
        let own: Vec<_> = own.into_iter().map(|it| self.piece_row(it, cx)).collect();
        let own = match own.is_empty() {
            true => vec![hint(match self.kind {
                Kind::Skill => {
                    "Write down how you want something done, then call it with / in the chat."
                }
                Kind::Template => {
                    "A brief that Uncut fills from the project. Write one, or duplicate one below."
                }
            })],
            false => own,
        };
        let title = match self.kind {
            Kind::Skill => "Yours",
            Kind::Template => "Your briefs",
        };
        groups.push(group(title, Some(new.into_any_element()), own));
        for owner in owners {
            let of_owner = others.iter().filter(|it| it.owner.as_ref() == Some(&owner));
            let rows: Vec<_> = of_owner
                .map(|piece| self.piece_row(piece.clone(), cx))
                .collect();
            let title = match self.kind {
                Kind::Skill => format!("From {owner}"),
                Kind::Template => "Briefs from Uncut".to_string(),
            };
            groups.push(group(title, None, rows));
        }
        groups
    }

    /// Skills of the user's Claude Code load by themselves. Here they are only called.
    fn of_claude(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let kits = self.models.kits.read(cx);
        let skills = kits.state().map(|state| &state.claude_skills[..])?;
        let rows = skills.iter().map(|skill| {
            let (id, name) = (skill.id.clone(), skill.name.clone());
            row(format!("claude-{id}"), &skill.id, &skill.description)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let chips = vec![skill_chip(&id, &name)];
                    let text = String::new();
                    this.models
                        .kits
                        .update(cx, |_, cx| cx.emit(ToChat { text, chips }));
                }))
                .into_any_element()
        });
        let rows: Vec<_> = rows.collect();
        (!rows.is_empty()).then(|| group("From your Claude Code", None, rows))
    }

    fn films(&self, cx: &Context<Self>) -> AnyElement {
        let kits = self.models.kits.read(cx);
        let films = kits.templates().iter().filter(|it| it.film.is_some());
        let rows: Vec<_> = films
            .map(|template| {
                let shown = template.clone();
                let about = film::about(template);
                row(format!("film-{}", template.id), &template.name, &about)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.show_film(shown.clone(), window, cx);
                    }))
                    .into_any_element()
            })
            .collect();
        let rows = match rows.is_empty() {
            true => vec![hint(
                "Keep an edit you like, then fill it with other footage and words.",
            )],
            false => rows,
        };
        let kits = self.models.kits.clone();
        let is_empty = self
            .models
            .session
            .read(cx)
            .kept_board()
            .is_none_or(|board| board.clips().next().is_none());
        let save = Button::secondary("save-film", "Save this edit as a template…")
            .disabled(is_empty.then_some("The timeline is empty"))
            .on_press(move |_, window, cx| film::ask_for_name(&kits, window, cx));
        let save = div().flex().pt(px(4.0)).child(save).into_any_element();
        group("Films", None, rows.into_iter().chain([save]))
    }

    fn asked(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let asked = trust::strip(&self.models, cx)?;
        Some(asked.into_any_element())
    }
}

impl Render for ListPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match &self.open {
            Some(Open::Piece(view)) => return view.clone().into_any_element(),
            Some(Open::Film(view)) => return view.clone().into_any_element(),
            None => {}
        }
        let refused = self.models.kits.read(cx).refused();
        let refused = refused.map(|why| Notice::new("refused", why.clone()).into_any_element());
        let groups = self.groups(cx);
        let content: Vec<_> = match self.kind {
            Kind::Skill => {
                let asked = self.asked(cx).into_iter();
                asked.chain(groups).chain(self.of_claude(cx)).collect()
            }
            Kind::Template => std::iter::once(self.films(cx)).chain(groups).collect(),
        };
        let name = match self.kind {
            Kind::Skill => "Skills",
            Kind::Template => "Templates",
        };
        page(name, &self.scroll, refused.into_iter().chain(content))
    }
}
