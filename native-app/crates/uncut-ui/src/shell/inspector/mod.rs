//! The Inspector: the values of what is selected, or the project's when nothing is.

mod arranging;
mod background;
mod captions;
mod checks;
mod drawn;
mod effects;
mod fonts;
mod graphic;
mod history;
mod motion_blur;
mod moves;
mod picture;
mod project;
mod rows;
mod section;
mod several;
mod shader;
mod sound;
mod text;
mod transition;
mod typed;
mod vision;

use std::sync::Arc;

use gpui::{
    AnyElement, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Point, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_model::{Id, ItemType};

use self::captions::{CaptionCards, Gallery, Translations};
use self::checks::Checks;
use self::history::History;
use self::rows::Items;
use self::section::Section;
pub use self::text::LOOKS;
use self::typed::{Target, Typed};
use crate::desk::Models;
use crate::menus::Ask;
use crate::parts::{Button, Scrollbar};
use crate::preferences::{prefer, preferences};
use crate::session::Switched;
use crate::theme;
use crate::timeline::board::{Board, Clip, ClipKind};
use crate::timeline::plan::{Keeps, sound_of};
use crate::transport::redraw_when_still;
use crate::values::{is_sound, leader};

const TRANSLATION: &str = "Translation";

pub struct Inspector {
    models: Models,
    typed: Vec<Typed>,
    scroll: ScrollHandle,
    /// What the sections were about when they were last drawn.
    subject: Option<Subject>,
    /// The other tab, while it shows.
    history: Option<Entity<History>>,
    shows_checks: bool,
    captions: Entity<CaptionCards>,
    translations: Entity<Translations>,
    gallery: Entity<Gallery>,
    checks: Entity<Checks>,
    /// What lies on the canvas stays where it is when the canvas gets another shape.
    keeps: Keeps,
    /// The component whose words get the keyboard when they are drawn.
    writes: Option<Id>,
    /// The translation comes in sight when it is drawn.
    shows_translation: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Values,
    History,
    Checks,
}

/// Items that get the same sections.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Clip,
    Text,
    Captions,
    Graphic,
    Sound,
}

fn kind_of(board: &Board, clip: &Clip) -> Kind {
    match clip.item.item_type {
        _ if is_sound(board, clip) => Kind::Sound,
        ItemType::Text => Kind::Text,
        ItemType::Captions => Kind::Captions,
        ItemType::Graphic | ItemType::Component => Kind::Graphic,
        _ => Kind::Clip,
    }
}

/// Another subject has other sections, which are read from the top.
#[derive(Clone, PartialEq, Eq)]
struct Subject {
    /// None for items of several kinds.
    kind: Option<Kind>,
    component: Option<Id>,
}

impl Subject {
    fn of(board: &Board, selected: &[Id]) -> Option<Self> {
        let lead = leader(board, selected)?;
        let kind = kind_of(board, lead);
        let chosen = Inspector::chosen(board, selected);
        Some(Self {
            kind: are_all(board, &chosen, kind).then_some(kind),
            component: lead.item.component.clone(),
        })
    }
}

fn are_all(board: &Board, ids: &[Id], kind: Kind) -> bool {
    let mut clips = ids.iter().filter_map(|id| board.clip(id));
    clips.all(|clip| kind_of(board, clip) == kind)
}

impl Inspector {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.elements, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.seen, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&models.session, |this, _, _: &Switched, cx| this.switch(cx))
            .detach();
        cx.subscribe(&models.desk, |this, _, ask: &Ask, cx| {
            if let Ask::Inspect { shows_checks } = ask {
                let tab = if *shows_checks {
                    Tab::Checks
                } else {
                    Tab::Values
                };
                this.show(tab, cx);
            }
        })
        .detach();
        redraw_when_still(&models.transport, cx);
        Self {
            captions: cx.new(|cx| CaptionCards::new(models.clone(), cx)),
            translations: cx.new(|cx| Translations::new(models.clone(), cx)),
            gallery: cx.new(|_| Gallery::new(models.clone())),
            checks: cx.new(|cx| Checks::new(models.clone(), cx)),
            models,
            typed: Vec::new(),
            scroll: ScrollHandle::new(),
            subject: None,
            history: None,
            shows_checks: false,
            keeps: Keeps::default(),
            writes: None,
            shows_translation: false,
        }
    }

    fn tab(&self) -> Tab {
        match (self.shows_checks, &self.history) {
            (true, _) => Tab::Checks,
            (false, Some(_)) => Tab::History,
            (false, None) => Tab::Values,
        }
    }

    /// History comes back in a project that was left with it.
    fn switch(&mut self, cx: &mut Context<Self>) {
        self.typed.clear();
        let open = self.models.session.read(cx).open();
        let dir = open.map(|open| &open.snapshot.dir);
        let kept = dir.is_some_and(|dir| preferences(cx).shows_history.contains(dir));
        let tab = if kept { Tab::History } else { Tab::Values };
        self.show(tab, cx);
    }

    fn choose_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        let open = self.models.session.read(cx).open();
        if let Some(dir) = open.map(|open| open.snapshot.dir.clone()) {
            prefer(cx, |it| it.keep_history_open(dir, tab == Tab::History));
        }
        self.show(tab, cx);
    }

    fn show(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if tab == self.tab() {
            return;
        }
        let models = self.models.clone();
        self.shows_checks = tab == Tab::Checks;
        self.history = (tab == Tab::History).then(|| cx.new(|cx| History::new(models, cx)));
        let is_shown = self.shows_checks;
        self.checks
            .update(cx, |checks, cx| checks.set_shown(is_shown, cx));
        cx.notify();
    }

    /// The keyboard goes to the first words of a component, in sight.
    pub fn write_words(&mut self, id: Id, cx: &mut Context<Self>) {
        let board = self.models.session.read(cx).kept_board();
        let component = board.and_then(|board| board.clip(&id)?.item.component.clone());
        let module = component.and_then(|it| self.models.modules.get(&it));
        if let Some(name) = module.and_then(|it| it.manifest["name"].as_str()) {
            prefer(cx, |preferences| {
                preferences.closed_sections.remove(name);
            });
        }
        self.writes = Some(id);
        self.show(Tab::Values, cx);
        cx.notify();
    }

    /// The keyboard goes to the translated card at the playhead, in sight.
    pub fn write_translation(&mut self, cx: &mut Context<Self>) {
        prefer(cx, |preferences| {
            preferences.closed_sections.remove(TRANSLATION);
        });
        self.shows_translation = true;
        self.translations
            .update(cx, |translations, cx| translations.write_at_playhead(cx));
        self.show(Tab::Values, cx);
        cx.notify();
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = self.tab();
        let tab = |name: &'static str, tab: Tab| {
            let is_chosen = tab == shown;
            let colour = if is_chosen {
                theme::TEXT
            } else {
                theme::TEXT_2
            };
            Button::quiet(name, name)
                .colour(colour)
                .without_fill()
                .selected(is_chosen)
                .on_press(cx.listener(move |this, _, _, cx| this.choose_tab(tab, cx)))
        };
        div()
            .id("inspector-tabs")
            .role(Role::Group)
            .aria_label("Inspector")
            .flex()
            .flex_none()
            .items_center()
            .h(px(theme::HEAD))
            .px(px(8.0))
            .child(tab("Inspector", Tab::Values))
            .child(tab("History", Tab::History))
            .child(tab("Checks", Tab::Checks))
    }

    fn values(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let session = self.models.session.read(cx);
        let selected = session.selected.clone();
        let board = session.board();
        let subject = board
            .as_ref()
            .and_then(|board| Subject::of(board, &selected));
        if subject != self.subject {
            self.scroll.set_offset(Point::default());
            self.subject = subject;
        }
        let sections = match &board {
            Some(board) => match leader(board, &selected) {
                Some(lead) => {
                    let ids = Self::chosen(board, &selected);
                    self.sections(board, lead, ids, window, cx)
                }
                None => self.project_sections(board, window, cx),
            },
            None => Vec::new(),
        };
        self.drop_words(&selected, window, cx);
        let translation = sections.iter().position(|it| it.name == TRANSLATION);
        if let Some(place) = translation.filter(|_| self.shows_translation) {
            self.scroll.scroll_to_item(place);
        }
        self.shows_translation = false;
        let sections: Vec<_> = sections
            .into_iter()
            .map(|section| {
                let is_open = !preferences(cx).closed_sections.contains(&*section.name);
                section.draw(is_open, cx)
            })
            .collect();
        let body = div()
            .id("inspector-body")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(14.0))
            .children(sections);
        div()
            .size_full()
            .child(body)
            .child(Scrollbar::new("inspector-scrollbar", &self.scroll))
            .into_any_element()
    }

    /// Open or closed for every kind of item, and the next time too.
    fn toggle(&self, name: &SharedString, cx: &mut Context<Self>) {
        prefer(cx, |preferences| {
            let closed = &mut preferences.closed_sections;
            if !closed.remove(&**name) {
                closed.insert(name.to_string());
            }
        });
    }

    /// The selected items without the sounds that only come along with their pictures.
    fn chosen(board: &Board, selected: &[Id]) -> Vec<Id> {
        let is_alone = |id: &&Id| {
            let clip = board.clip(id);
            let is_sound = clip.is_some_and(|clip| is_sound(board, clip));
            let mates = board.mates(id);
            clip.is_some() && !(is_sound && selected.iter().any(|it| mates.contains(&it.as_str())))
        };
        selected.iter().filter(is_alone).cloned().collect()
    }

    fn sections(
        &mut self,
        board: &Arc<Board>,
        lead: &Clip,
        ids: Vec<Id>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Section> {
        let kind = kind_of(board, lead);
        let is_one_kind = are_all(board, &ids, kind);
        let models = self.models.clone();
        let items = Items::new(&models, board, ids, lead);
        let count = (items.ids.len() > 1).then(|| items.count(cx));
        let sections = match kind {
            _ if !is_one_kind => several::sections(&items, cx),
            Kind::Clip if lead.kind == ClipKind::Nested => vec![items.sequence()],
            Kind::Clip => clip_sections(&items, cx),
            Kind::Sound => sound_sections(&items, cx),
            Kind::Text => self.text_sections(&items, window, cx),
            Kind::Captions => self.captions_sections(&items, window, cx),
            Kind::Graphic => {
                let own = match items.are_backgrounds() {
                    true => vec![items.background()],
                    false => self.properties(&items, window, cx),
                };
                let elements = self.elements(&items, window, cx);
                let rest = [items.graphic_layout(cx), items.animations(cx)];
                own.into_iter()
                    .chain(elements)
                    .chain(rest)
                    .chain(items.following(cx))
                    .chain(items.motion_blur())
                    .chain(items.track())
                    .collect()
            }
        };
        count.into_iter().chain(sections).collect()
    }

    fn text_sections(
        &mut self,
        items: &Items,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Section> {
        let mut sections = Vec::new();
        let texts = items.texts_of_one_look();
        let is_one = texts.len() == 1;
        let fields = texts.into_iter().enumerate().map(|(index, clip)| {
            let now = clip.item.text.clone().unwrap_or_default();
            let target = Target::Text(clip.item.id.clone());
            let name = match is_one {
                true => "Text".to_string(),
                false => format!("Text {}", index + 1),
            };
            let field = self.typed(target.clone(), name.clone().into(), &now, window, cx);
            let accent = self.accent(&target, cx);
            let accent = accent.map(|button| match is_one {
                true => button,
                false => button.named(format!("Accent in {}", name.to_lowercase())),
            });
            (field, accent.map(|it| it.disabled(items.locked.clone())))
        });
        sections.extend(text::content(fields.collect()));
        sections.push(items.look_of_text());
        sections.push(items.typography(window, cx));
        sections.push(items.fill());
        sections.extend(items.decorations(cx));
        sections.push(items.animations(cx));
        sections.push(items.text_layout(cx));
        sections.extend(items.following(cx));
        sections.extend(items.track());
        sections
    }

    fn captions_sections(
        &self,
        items: &Items,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Section> {
        let lead = items.item();
        let style = lead.style.as_ref();
        let chosen = style.and_then(|style| Some(style.get("captionStyle")?.as_str()?.to_string()));
        self.gallery.update(cx, |gallery, cx| {
            gallery.show(
                items.board,
                items.ids.clone(),
                chosen,
                items.locked.clone(),
                cx,
            );
        });
        let is_one = items.ids.len() == 1;
        let shown = is_one.then(|| lead.id.clone());
        let is_translated = lead
            .translations
            .as_ref()
            .is_some_and(|all| !all.is_empty());
        let translated = shown.clone().filter(|_| is_translated);
        self.translations.update(cx, |translations, cx| {
            translations.show(translated.clone(), cx);
        });
        self.captions
            .update(cx, |captions, cx| captions.show(shown, cx));
        let words =
            is_one.then(|| Section::new("Words", vec![self.captions.clone().into_any_element()]));
        let gallery = Section::new("Style", vec![self.gallery.clone().into_any_element()]);
        let translations = translated.map(|_| {
            Section::new(
                TRANSLATION,
                vec![self.translations.clone().into_any_element()],
            )
        });
        let mut sections: Vec<Section> = words.into_iter().collect();
        let languages = items.languages(cx);
        match translations {
            Some(translations) => sections.extend([languages, translations, gallery]),
            None => sections.extend([gallery, languages]),
        }
        sections.extend(items.caption_sections());
        sections.extend([
            items.look_of_text(),
            items.typography(window, cx),
            items.fill(),
        ]);
        sections.extend(items.decorations(cx));
        sections.push(items.text_layout(cx));
        sections.extend(items.track());
        sections
    }
}

fn clip_sections(items: &Items, cx: &gpui::App) -> Vec<Section> {
    let mut sections = vec![items.transform(cx), items.crop(cx)];
    if items.lead.is_timed() {
        sections.push(items.speed(cx));
    }
    sections.push(items.adjust(cx));
    sections.push(items.effects(cx));
    sections.extend(items.following(cx));
    sections.extend(items.transition(cx));
    sections.extend(linked_sound(items, cx));
    sections.extend(items.track());
    sections
}

fn sound_sections(items: &Items, cx: &gpui::App) -> Vec<Section> {
    let own = [items.volume(cx), items.speed(cx)];
    own.into_iter()
        .chain(items.track_sound(cx))
        .chain(items.track())
        .collect()
}

/// The sound of clips, which is an item of its own when the two are linked.
fn linked_sound(items: &Items, cx: &gpui::App) -> Option<Section> {
    let board = items.board;
    let sounds = items.ids.iter().filter_map(|id| sound_of(board, id));
    let ids: Vec<Id> = sounds.map(|sound| sound.id.clone()).collect();
    let lead = board.clip(ids.first()?)?;
    let has_sound = lead.media.as_ref().is_some_and(|media| {
        let probe = media.probe.as_ref();
        probe.is_none_or(|probe| probe.has_audio != Some(false))
    });
    let sounds = Items::new(items.models, board, ids, lead);
    has_sound.then(|| sounds.volume(cx))
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (self.shows_checks, self.history.clone()) {
            (true, _) => self.checks.clone().into_any_element(),
            (false, Some(history)) => history.into_any_element(),
            (false, None) => self.values(window, cx),
        };
        div()
            .id("inspector")
            .role(Role::Complementary)
            .aria_label("Inspector")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::PANEL)
            .child(self.tabs(cx))
            .child(div().relative().flex_1().min_h_0().child(body))
    }
}
