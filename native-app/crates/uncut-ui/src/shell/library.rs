//! The library: its sections in one header.

mod results;
mod rows;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClickEvent, Context, Div, Entity,
    InteractiveElement as _, IntoElement, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent,
    ObjectFit, ParentElement as _, PathPromptOptions, Pixels, Point, Render, RenderImage, Role,
    ScrollStrategy, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, UniformListScrollHandle, Window, canvas, div, img, px, relative,
    uniform_list,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_core::plan::MediaPart;
use uncut_model::{Media, MediaKind};
use uncut_protocol::Import;

use self::results::Results;
use self::rows::Scrub;
use super::brand::BrandLibrary;
use super::effects::EffectLibrary;
use super::generate::Generate;
use super::link;
use super::media_analysis;
use super::media_copies;
use super::media_marks;
use super::media_wave;
use super::missing;
use super::notes::NoteList;
use super::rail;
use super::sounds::SoundLibrary;
use super::titles::TitleLibrary;
use super::transcript::Transcript;
use crate::assets::Icon;
use crate::commands::LATER;
use crate::desk::{Models, Section};
use crate::finder::Question;
use crate::glimpse::Glimpse;
use crate::keymap::{Command, command_of, key_of};
use crate::menus::{Act, Ask, On, media_menu};
use crate::number::clock;
use crate::parts::{
    Button, Entry, Item, Look as _, Popups, Select, TextField, glow, icon, leave_after_click, words,
};
use crate::preferences::{on_preferences, prefer, preferences};
use crate::shell::record::Record;
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::incoming::{Carried, MediaDrag};
use crate::timeline::lanes::import_files;
use crate::timeline::plan::{add_media, place_of_added};

const SIDE: f32 = 16.0;
const GAP: f32 = 8.0;
const TILE: f32 = 120.0;
/// The name and the line of used parts under a tile, with the space after them.
const UNDER: f32 = 32.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Sort {
    Added,
    Name,
    Length,
    Kind,
}

impl Sort {
    const ALL: [Self; 4] = [Self::Added, Self::Name, Self::Length, Self::Kind];

    fn name(self) -> &'static str {
        match self {
            Self::Added => "In the order added",
            Self::Name => "By name",
            Self::Length => "Longest first",
            Self::Kind => "By kind",
        }
    }
}

pub struct Library {
    models: Models,
    generate: Entity<Generate>,
    record: Entity<Record>,
    transcript: Entity<Transcript>,
    sounds: Entity<SoundLibrary>,
    titles: Entity<TitleLibrary>,
    effects: Entity<EffectLibrary>,
    brand: Entity<BrandLibrary>,
    notes: Entity<NoteList>,
    sort: Sort,
    search: Option<Entity<InputState>>,
    /// The search goes through every project.
    is_everywhere: bool,
    results: Results,
    chosen: Option<SharedString>,
    scrub: Option<Scrub>,
    scroll: UniformListScrollHandle,
    width: f32,
}

impl Library {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |this, _, cx| {
            this.forget_gone(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&models.desk, |this, _, cx| {
            this.forget_scrub(cx);
            cx.notify();
        })
        .detach();
        cx.observe(&models.transport, |this, transport, cx| {
            if transport.read(cx).runs() {
                this.models.glimpse.update(cx, Glimpse::close);
            }
        })
        .detach();
        cx.observe(&models.imports, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.missing, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.analyses, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.words, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&models.desk, |this, _, ask: &Ask, cx| {
            if let Ask::ShowMedia(id) = ask {
                this.show_media(id, cx);
            }
        })
        .detach();
        cx.observe(&models.sounds, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.finder, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.links, |_, _, cx| cx.notify()).detach();
        on_preferences(cx, |_, cx| cx.notify());
        cx.observe(&models.copies, |_, _, cx| cx.notify()).detach();
        Self {
            generate: cx.new(|cx| Generate::new(models.clone(), window, cx)),
            record: cx.new(|cx| Record::new(models.clone(), window, cx)),
            transcript: cx.new(|cx| Transcript::new(models.clone(), window, cx)),
            sounds: cx.new(|cx| SoundLibrary::new(models.clone(), window, cx)),
            titles: cx.new(|cx| TitleLibrary::new(models.clone(), window, cx)),
            effects: cx.new(|cx| EffectLibrary::new(models.clone(), window, cx)),
            brand: cx.new(|cx| BrandLibrary::new(models.clone(), window, cx)),
            notes: cx.new(|cx| NoteList::new(models.clone(), cx)),
            models,
            sort: Sort::Added,
            search: None,
            is_everywhere: false,
            results: Results::new(),
            chosen: None,
            scrub: None,
            scroll: UniformListScrollHandle::new(),
            width: 0.0,
        }
    }

    fn forget_gone(&mut self, cx: &mut Context<Self>) {
        let Some(scrub) = &self.scrub else { return };
        let board = self.models.session.read(cx).kept_board();
        let is_here = board.is_some_and(|board| scrub.is_in(&board));
        if !is_here {
            self.forget_scrub(cx);
        }
    }

    /// Chooses a media and brings its tile into sight.
    fn show_media(&mut self, id: &str, cx: &mut Context<Self>) {
        self.close_search(cx);
        self.chosen = Some(id.to_string().into());
        if let Some(board) = self.models.session.read(cx).kept_board() {
            let media = self.shown_media(&board, cx);
            if let Some(place) = media.iter().position(|media| media.id == id) {
                let row = place / self.columns();
                self.scroll.scroll_to_item(row, ScrollStrategy::Center);
            }
        }
        cx.notify();
    }

    fn columns(&self) -> usize {
        let room = self.width - 2.0 * SIDE + GAP;
        ((room / (TILE + GAP)).floor() as usize).max(1)
    }

    fn poster(&self, media: &Media, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        if media.kind == MediaKind::Audio {
            return None;
        }
        self.models
            .pictures
            .update(cx, |pictures, cx| pictures.poster(&media.id, cx))
    }

    pub fn transcript(&self) -> &Entity<Transcript> {
        &self.transcript
    }

    #[cfg(feature = "driver")]
    pub fn titles(&self) -> &Entity<TitleLibrary> {
        &self.titles
    }

    #[cfg(feature = "driver")]
    pub fn effects(&self) -> &Entity<EffectLibrary> {
        &self.effects
    }

    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            self.transcript
                .update(cx, |transcript, cx| transcript.set_width(width, cx));
            self.titles
                .update(cx, |titles, cx| titles.set_width(width, cx));
            self.effects
                .update(cx, |effects, cx| effects.set_width(width, cx));
            cx.notify();
        }
    }

    fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.search {
            Some(_) => self.close_search(cx),
            None => self.open_search(window, cx),
        }
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Name or words"));
        cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.ask(cx);
            }
        })
        .detach();
        input.update(cx, |input, cx| input.focus(window, cx));
        self.search = Some(input);
        cx.notify();
    }

    fn close_search(&mut self, cx: &mut Context<Self>) {
        self.search = None;
        self.is_everywhere = false;
        self.ask(cx);
    }

    fn search_everywhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_none() {
            self.open_search(window, cx);
        }
        self.is_everywhere = true;
        self.ask(cx);
    }

    fn typed(&self, cx: &App) -> String {
        let typed = self.search.as_ref().map(|input| input.read(cx).value());
        typed.unwrap_or_default().trim().to_string()
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let question = Question {
            words: self.typed(cx),
            is_everywhere: self.is_everywhere,
        };
        let finder = self.models.finder.clone();
        finder.update(cx, |finder, cx| finder.ask(question, cx));
        cx.notify();
    }

    fn search_field(&self, input: &Entity<InputState>, cx: &Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let scope = Select::new(
            "media-scope",
            "Where to search",
            ["This project", "All projects"],
            Some(usize::from(self.is_everywhere)),
            move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.is_everywhere = index == 1;
                    this.ask(cx);
                });
            },
        );
        let field = TextField::new("Search the media", input).with_icon(Icon::Search);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .px(px(SIDE - 4.0))
            .pb(px(8.0))
            .child(div().flex_1().min_w_0().child(field))
            .child(scope)
    }

    fn sources(this: &Entity<Self>, models: &Models) -> Vec<Entry> {
        let (files, links, this) = (models.clone(), models.clone(), this.clone());
        vec![
            Item::new("Import files…", move |window, cx| {
                choose_files(&files, window, cx);
            })
            .into(),
            Item::new("From a link…", move |window, cx| {
                link::open(&links, window, cx);
            })
            .into(),
            Item::new("From another project", move |window, cx| {
                this.update(cx, |this, cx| this.search_everywhere(window, cx));
            })
            .into(),
        ]
    }

    fn sort_entries(this: &Entity<Self>, cx: &App) -> Vec<Entry> {
        let current = this.read(cx).sort;
        let entry = |sort: Sort| {
            let this = this.clone();
            Item::new(sort.name(), move |_, cx| {
                this.update(cx, |this, cx| {
                    this.sort = sort;
                    cx.notify();
                });
            })
            .checked(sort == current)
            .into()
        };
        let is_list = preferences(cx).lists_media;
        let look = |name: &'static str, lists: bool| {
            Item::new(name, move |_, cx| prefer(cx, |it| it.lists_media = lists))
                .checked(is_list == lists)
                .into()
        };
        let mut entries = vec![look("Grid", false), look("List", true), Entry::Line];
        entries.extend(Sort::ALL.map(entry));
        entries
    }

    /// What stands beside the name of the section.
    fn beside(&self, section: Section, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        match section {
            Section::Media => Some(self.media_tools(cx)),
            Section::Transcript => self.transcript.read(cx).fold(&self.transcript, window, cx),
            Section::Sound => Some(self.sounds.read(cx).kinds(cx)),
            Section::Titles => Some(TitleLibrary::groups(&self.titles, cx)),
            Section::Effects => Some(EffectLibrary::groups(&self.effects, cx)),
            Section::Notes => Some(NoteList::tools(&self.models)),
            _ => None,
        }
    }

    fn media_tools(&self, cx: &Context<Self>) -> AnyElement {
        let (find, sort, add) = (cx.entity(), cx.entity(), cx.entity());
        let models = self.models.clone();
        div()
            .flex()
            .child(
                Button::icon("find-media", Icon::Search, "Find")
                    .selected(self.search.is_some())
                    .without_fill()
                    .on_press(move |_, window, cx| {
                        find.update(cx, |this, cx| this.toggle_search(window, cx));
                    }),
            )
            .child(
                Button::icon("sort-media", Icon::Sort, "View and sort")
                    .icon_size(15.0)
                    .on_press(move |press, window, cx| {
                        let entries = Self::sort_entries(&sort, cx);
                        Popups::menu_under_right(press, entries, window, cx);
                    }),
            )
            .child(
                Button::icon("import-media", Icon::Plus, "Add media").on_press(
                    move |press, window, cx| {
                        let entries = Self::sources(&add, &models);
                        Popups::menu_under_right(press, entries, window, cx);
                    },
                ),
            )
            .into_any_element()
    }

    fn heading(name: &'static str, beside: Option<AnyElement>) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .h(px(36.0))
            .mt(px(9.0))
            .pl(px(SIDE))
            .pr(px(9.0))
            .child(words(name, theme::BODY, theme::TEXT).font_weight(theme::SEMIBOLD))
            .children(beside)
            .into_any_element()
    }

    fn shown_media(&self, board: &Board, cx: &App) -> Vec<Arc<Media>> {
        let wanted = self.typed(cx).to_lowercase();
        let media = board.project.media.iter();
        let fits = |media: &&Arc<Media>| media.name.to_lowercase().contains(&wanted);
        let mut media: Vec<Arc<Media>> = media.filter(fits).cloned().collect();
        let length = |media: &Media| frames_of(media);
        match self.sort {
            Sort::Added => {}
            Sort::Name => media.sort_by_key(|media| media.name.to_lowercase()),
            Sort::Length => media.sort_by(|a, b| length(b).total_cmp(&length(a))),
            Sort::Kind => media.sort_by_key(|media| match media.kind {
                MediaKind::Video => 0,
                MediaKind::Image => 1,
                MediaKind::Audio => 2,
            }),
        }
        media
    }

    fn grid(&self, board: Arc<Board>, cx: &mut Context<Self>) -> AnyElement {
        let media = Rc::new(self.shown_media(&board, cx));
        if media.is_empty() {
            return note("Drop footage anywhere in the window, or press the plus.");
        }
        let is_list = preferences(cx).lists_media;
        let columns = if is_list { 1 } else { self.columns() };
        let rows = media.len().div_ceil(columns);
        let list = uniform_list(
            "media",
            rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let row = |row: usize| {
                    if is_list {
                        return this.row(&board, &media[row], cx);
                    }
                    let from = row * columns;
                    let media = &media[from..(from + columns).min(media.len())];
                    this.tiles(&board, media, cx).into_any_element()
                };
                range.map(row).collect::<Vec<_>>()
            }),
        );
        div()
            .id("media")
            .role(Role::List)
            .aria_label("Media")
            .flex_1()
            .min_h_0()
            .child(list.track_scroll(&self.scroll).size_full())
            .into_any_element()
    }

    fn tile(
        &self,
        board: &Arc<Board>,
        media: &Arc<Media>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = SharedString::from(media.id.clone());
        let is_chosen = self.chosen.as_ref() == Some(&id);
        let seconds = frames_of(media) / board.fps;
        let poster = self.poster(media, cx);
        let picture = self.scrubbed(board, media, cx).or_else(|| poster.clone());
        let wave = media_wave::over(&self.models, media, poster.as_deref(), cx);
        let is_blank = || {
            let pictures = self.models.pictures.read(cx);
            pictures.has_no_poster(&media.id)
        };
        let instead = match media.kind {
            _ if wave.is_some() => None,
            MediaKind::Audio => Some(Icon::Sound),
            MediaKind::Image if is_blank() => Some(Icon::Generate),
            _ if is_blank() => Some(Icon::Media),
            _ => None,
        };
        let has_length = seconds > 0.0 && media.kind != MediaKind::Image;
        let length = has_length.then(|| {
            words(clock(seconds), theme::TINY, theme::TEXT)
                .font_weight(theme::MEDIUM)
                .figures()
                .absolute()
                .right(px(4.0))
                .bottom(px(4.0))
                .px(px(4.0))
                .py(px(1.0))
                .rounded(theme::RADIUS_CLIP)
                .bg(theme::faded(0x000000, 0.65))
        });
        let group = SharedString::from(format!("tile-{id}"));
        let plus = div()
            .absolute()
            .left(px(4.0))
            .top(px(4.0))
            .flex()
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::faded(0x000000, 0.65))
            .invisible()
            .group_hover(group.clone(), |style| style.visible())
            .children(self.acts(media, cx));
        let analysed = media_analysis::over(&self.models, media, cx);
        let length = length.filter(|_| analysed.is_none());
        let frame = div()
            .relative()
            .w_full()
            .h(px(width * 9.0 / 16.0))
            .flex()
            .rounded(theme::RADIUS_CLIP)
            .overflow_hidden()
            .bg(theme::RAISED)
            .when_some(picture, |it, picture: Arc<gpui::RenderImage>| {
                let is_wide = media.kind == MediaKind::Image && is_wide(&picture);
                it.when(is_wide, |it| it.px(px(8.0))).child(
                    img(picture)
                        .size_full()
                        .object_fit(match is_wide {
                            true => ObjectFit::Contain,
                            false => ObjectFit::Cover,
                        })
                        .rounded(theme::RADIUS_CLIP),
                )
            })
            .when_some(instead, |it, instead| {
                let instead = icon(instead, 20.0, theme::TEXT_3);
                it.flex().items_center().justify_center().child(instead)
            })
            .children(wave)
            .children(length)
            .children(self.scrubber(media, cx))
            .child(plus)
            .children(media_copies::badge(&self.models, media, cx))
            .child(
                div()
                    .absolute()
                    .left(px(4.0))
                    .bottom(px(4.0))
                    .max_w(relative(0.68))
                    .flex()
                    .gap(px(4.0))
                    .children(self.marks(media, cx)),
            )
            .children(analysed)
            .children(missing::badge(&self.models, media, cx))
            .when(is_chosen, |it| {
                it.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(theme::RADIUS_CLIP)
                        .border_2()
                        .border_color(theme::ACCENT),
                )
            });
        self.holding(board, media, poster, cx)
            .group(group)
            .flex_none()
            .w(px(width))
            .rounded(theme::RADIUS_CLIP)
            .child(frame)
            .child(used_line(board, media))
            .child(
                words(media.name.clone(), theme::SMALL, theme::TEXT_2)
                    .file_name()
                    .pt(px(2.0)),
            )
            .into_any_element()
    }

    /// The first look at a generated media asks which models there are, to name its own.
    fn marks(&self, media: &Media, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let generate = self.generate.clone();
        let credit = generate.update(cx, |generate, cx| generate.credit(media, cx));
        media_marks::marks(media, credit.as_deref())
    }

    /// The buttons of a media, which show while the pointer is over it.
    fn acts(&self, media: &Arc<Media>, cx: &mut Context<Self>) -> [Button; 2] {
        let id = &media.id;
        let (models, added) = (self.models.clone(), media.clone());
        let add = Button::icon(
            SharedString::from(format!("add-{id}")),
            Icon::Plus,
            format!("Add {} {}", media.name, place_of_added(media)),
        )
        .on_press(move |_, window, cx| add_to_timeline(&models, &added, window, cx));
        let (this, held) = (cx.weak_entity(), media.clone());
        let more = Button::icon(
            SharedString::from(format!("more-{id}")),
            Icon::More,
            format!("More for {}", media.name),
        )
        .on_press(move |press, window, cx| {
            let Some(this) = this.upgrade() else { return };
            let (this, at) = (this.read(cx), press.bounds.bottom_left());
            let entries = tile_menu(&this.models, &held, this.skimmed(&held), at, cx);
            Popups::menu_under(press, entries, window, cx);
        });
        [add, more].map(|it| it.height(theme::DENSE).colour(theme::TEXT))
    }

    /// What a tile and a row of the list both do.
    fn holding(
        &self,
        board: &Board,
        media: &Arc<Media>,
        poster: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = SharedString::from(media.id.clone());
        let seconds = frames_of(media) / board.fps;
        let has_length = seconds > 0.0 && media.kind != MediaKind::Image;
        let (chosen, is_chosen) = (id.clone(), self.chosen.as_ref() == Some(&id));
        let carried = MediaDrag {
            media: media.clone(),
            part: None,
            picture: poster,
        };
        let (models, held) = (self.models.clone(), media.clone());
        let typed = move |at: Point<Pixels>, cx: &App| tile_menu(&models, &held, None, at, cx);
        let pointed = media.clone();
        let place = Rc::new(Cell::new(Bounds::default()));
        let placed = place.clone();
        let (models, added) = (self.models.clone(), media.clone());
        div()
            .id(id)
            .role(Role::ListItem)
            .aria_label(match has_length {
                true => format!("{}, {}", media.name, clock(seconds)),
                false => media.name.clone(),
            })
            .aria_selected(is_chosen)
            .relative()
            .child(
                canvas(move |bounds, _, _| placed.set(bounds), |_, _, _, _| ())
                    .absolute()
                    .size_full(),
            )
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(glow)
            .on_hover({
                let (transport, media) = (self.models.transport.clone(), media.clone());
                move |is_over, _, cx| {
                    transport.update(cx, |transport, _| transport.point_at(&media, *is_over));
                }
            })
            .on_click(cx.listener({
                let media = media.clone();
                move |this, event: &ClickEvent, _, cx| {
                    this.chosen = Some(chosen.clone());
                    cx.notify();
                    if event.click_count() == 2 {
                        let transport = this.models.transport.clone();
                        transport.update(cx, |it, cx| it.open_source(&media, false, cx));
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.models.glimpse.update(cx, Glimpse::close);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let (at, skimmed) = (event.position, this.skimmed(&pointed));
                    let entries = tile_menu(&this.models, &pointed, skimmed, at, cx);
                    Popups::menu_of("Media", at, entries, window, cx);
                }),
            )
            .on_drag(carried, |drag, grip, _, cx| {
                cx.new(|_| Carried::media(drag, grip))
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if let Some(act) = act_of(event, &models, window, cx) {
                    cx.stop_propagation();
                    if !event.is_held {
                        act.run(&on_media(&models, &added, cx), &models, window, cx);
                    }
                } else if asks_for_menu(&event.keystroke) {
                    cx.stop_propagation();
                    let at = place.get().center();
                    Popups::menu_of("Media", at, typed(at, cx), window, cx);
                } else if event.keystroke.key == "enter" {
                    cx.stop_propagation();
                    add_to_timeline(&models, &added, window, cx);
                } else if event.keystroke.key == "space" {
                    cx.stop_propagation();
                    let transport = models.transport.clone();
                    transport.update(cx, |transport, cx| {
                        transport.point_at(&added, true);
                        transport.take_key(Command::Play, cx);
                    });
                }
            })
    }
}

fn on_media(models: &Models, media: &Media, cx: &App) -> On {
    On {
        media: Some(media.id.clone()),
        ..On::here(models, cx)
    }
}

/// What a key of the timeline does to a media.
fn act_of(event: &KeyDownEvent, models: &Models, window: &Window, cx: &App) -> Option<Act> {
    let key = key_of(&event.keystroke, models.host.key_code(), window);
    match command_of(&key, cx)? {
        Command::Delete => Some(Act::RemoveMedia),
        Command::AddToChat => Some(Act::MediaToChat),
        _ => None,
    }
}

fn tile_menu(
    models: &Models,
    media: &Media,
    skimmed: Option<f64>,
    at: Point<Pixels>,
    cx: &App,
) -> Vec<Entry> {
    let on = On {
        skimmed,
        ..on_media(models, media, cx).at(at)
    };
    let mut own = missing::entries(models, media, cx);
    own.extend(media_analysis::entries(models, media, cx));
    media_menu(on, own, models, cx)
}

/// The keys that open a menu without a pointer, on a Mac's keyboard and on others.
fn asks_for_menu(stroke: &Keystroke) -> bool {
    match stroke.key.as_str() {
        "menu" => true,
        "f10" => stroke.modifiers.shift,
        "enter" => stroke.modifiers.control,
        _ => false,
    }
}

/// A logo or a banner, of which a tile would cut most away.
fn is_wide(picture: &gpui::RenderImage) -> bool {
    let size = picture.size(0);
    f64::from(size.width.0) > 2.4 * f64::from(size.height.0)
}

/// A media's length in frames of the project, 0 when it isn't known.
fn frames_of(media: &Media) -> f64 {
    let probe = media.probe.as_ref();
    probe.and_then(|probe| probe.frames).unwrap_or(0.0)
}

/// Shows which part of a media the timeline uses.
fn used_line(board: &Board, media: &Media) -> impl IntoElement + use<> {
    let whole = frames_of(media);
    let mut parts: Vec<(f32, f32)> = Vec::new();
    if whole > 0.0 && media.kind != MediaKind::Image {
        for clip in board.clips_with(&media.id) {
            let from = (clip.source_in / whole) as f32;
            let length = (clip.duration * clip.speed() / whole) as f32;
            let part = (from.clamp(0.0, 1.0), length.min(1.0 - from).max(0.02));
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
    }
    let parts = parts.into_iter().map(|(from, length)| {
        div()
            .absolute()
            .top_0()
            .left(relative(from))
            .w(relative(length))
            .h_full()
            .rounded(px(1.0))
            .bg(theme::ACCENT)
    });
    div()
        .relative()
        .mt(px(3.0))
        .h(px(2.0))
        .rounded(px(1.0))
        .bg(theme::faded(0xffffff, 0.1))
        .children(parts)
}

/// How far the files are that were just brought in.
fn reading((done, total): (usize, usize)) -> impl IntoElement {
    let text = match total {
        1 => "Reading 1 file".to_string(),
        _ => format!("Reading {total} files, {done} done"),
    };
    let part = done as f32 / total as f32;
    let line = div()
        .h(px(2.0))
        .rounded(px(1.0))
        .bg(theme::faded(0xffffff, 0.1))
        .child(div().h_full().w(relative(part)).bg(theme::ACCENT));
    div()
        .id("reading")
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_none()
        .flex_col()
        .gap(px(5.0))
        .px(px(SIDE))
        .pb(px(10.0))
        .child(words(text, theme::SMALL, theme::TEXT_2))
        .child(line)
}

fn note(text: impl Into<SharedString>) -> AnyElement {
    let text = text.into();
    words(text.clone(), theme::SMALL, theme::TEXT_3)
        .id("library-note")
        .role(Role::Status)
        .aria_label(text)
        .whitespace_normal()
        .px(px(SIDE))
        .pt(px(8.0))
        .into_any_element()
}

pub fn add_to_timeline(models: &Models, media: &Media, window: &mut Window, cx: &mut App) {
    add_part_to_timeline(models, media, None, window, cx);
}

pub fn add_part_to_timeline(
    models: &Models,
    media: &Media,
    part: Option<MediaPart>,
    window: &mut Window,
    cx: &mut App,
) {
    let playhead = models.transport.read(cx).frame();
    let photo = preferences(cx).photo_seconds;
    models.session.update(cx, |session, cx| {
        if let Some(board) = session.kept_board() {
            session.edit(add_media(&board, media, part, photo, playhead), window, cx);
        }
    });
    models.glimpse.update(cx, Glimpse::close);
    leave_after_click(window, cx);
}

pub fn choose_files(models: &Models, window: &mut Window, cx: &mut App) {
    let chosen = crate::away::choose(
        PathPromptOptions {
            files: true,
            directories: true,
            multiple: true,
            prompt: Some("Import".into()),
        },
        window,
        cx,
    );
    let models = models.clone();
    window
        .spawn(cx, async move |cx| {
            let Some(paths) = chosen.await else {
                return;
            };
            let paths = paths.iter().map(|path| path.display().to_string());
            let import = Import {
                paths: paths.collect(),
                drop: None,
            };
            cx.update(|window, cx| import_files(&models, import, window, cx))
                .ok();
        })
        .detach();
}

impl Render for Library {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = self.models.desk.read(cx).section;
        let (_, name) = section.look();
        let is_media = section == Section::Media;
        let input = self.search.clone().filter(|_| is_media);
        let finds = self.is_everywhere || !self.typed(cx).is_empty();
        let state = input.as_ref().and_then(|_| self.index_state(cx));
        let search = input.map(|input| self.search_field(&input, cx).into_any_element());
        let downloads = match is_media {
            true => self.downloads(cx),
            false => Vec::new(),
        };
        let progress = self.models.imports.read(cx).progress(cx).map(reading);
        let board = self.models.session.read(cx).kept_board();
        let body = match (section, board) {
            (Section::Media, Some(board)) if finds => self.found(board, cx),
            (Section::Media, Some(board)) => self.grid(board, cx),
            (Section::Transcript, _) => self.transcript.clone().into_any_element(),
            (Section::Sound, _) => self.sounds.clone().into_any_element(),
            (Section::Titles, _) => self.titles.clone().into_any_element(),
            (Section::Effects, _) => self.effects.clone().into_any_element(),
            (Section::Brand, _) => self.brand.clone().into_any_element(),
            (Section::Record, _) => self.record.clone().into_any_element(),
            (Section::Generate, _) => self.generate.clone().into_any_element(),
            (Section::Notes, _) => self.notes.clone().into_any_element(),
            _ => note(format!("{name}: {}.", LATER.to_lowercase())),
        };
        div()
            .id("library")
            .role(Role::Complementary)
            .aria_label("Library")
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::PANEL)
            .child(rail::tabs(&self.models, cx))
            .child(Self::heading(name, self.beside(section, window, cx)))
            .child(self.record.read(cx).unfinished())
            .children(progress.filter(|_| is_media))
            .children(missing::notice(&self.models, cx).filter(|_| is_media))
            .children(downloads)
            .children(search)
            .children(state)
            .child(body)
    }
}
