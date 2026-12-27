//! The library: eight sections in one header. This build has the media.

use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ObjectFit, ParentElement as _, PathPromptOptions, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    UniformListScrollHandle, Window, div, img, px, relative, uniform_list,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_model::{Media, MediaKind};
use uncut_protocol::Import;

use super::generate::Generate;
use super::media_analysis;
use super::media_copies::{self, Copies};
use super::sounds::SoundLibrary;
use super::transcript::Transcript;
use crate::assets::Icon;
use crate::commands::LATER;
use crate::desk::{Models, Section};
use crate::number::clock;
use crate::parts::{Button, Entry, Item, Look as _, Popups, TextField, icon, ring, words};
use crate::preferences::preferences;
use crate::theme;
use crate::timeline::board::Board;
use crate::timeline::incoming::{Carried, MediaDrag};
use crate::timeline::lanes::import_files;
use crate::timeline::plan::add_media;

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
}

impl Sort {
    const ALL: [Self; 3] = [Self::Added, Self::Name, Self::Length];

    fn name(self) -> &'static str {
        match self {
            Self::Added => "In the order added",
            Self::Name => "By name",
            Self::Length => "Longest first",
        }
    }
}

pub struct Library {
    models: Models,
    generate: Entity<Generate>,
    transcript: Entity<Transcript>,
    sounds: Entity<SoundLibrary>,
    sort: Sort,
    search: Option<Entity<InputState>>,
    copies: Entity<Copies>,
    chosen: Option<SharedString>,
    scroll: UniformListScrollHandle,
    width: f32,
}

impl Library {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.desk, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.imports, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.analyses, |_, _, cx| cx.notify())
            .detach();
        cx.observe(&models.words, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.sounds, |_, _, cx| cx.notify()).detach();
        let copies = cx.new(|cx| Copies::new(&models.session, window, cx));
        cx.observe(&copies, |_, _, cx| cx.notify()).detach();
        Self {
            generate: cx.new(|cx| Generate::new(models.clone(), window, cx)),
            transcript: cx.new(|cx| Transcript::new(models.clone(), window, cx)),
            sounds: cx.new(|cx| SoundLibrary::new(models.clone(), window, cx)),
            models,
            sort: Sort::Added,
            search: None,
            copies,
            chosen: None,
            scroll: UniformListScrollHandle::new(),
            width: 0.0,
        }
    }

    #[cfg(feature = "driver")]
    pub fn transcript(&self) -> &Entity<Transcript> {
        &self.transcript
    }

    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            self.transcript
                .update(cx, |transcript, cx| transcript.set_width(width, cx));
            cx.notify();
        }
    }

    fn tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.models.desk.read(cx).section;
        let tabs = Section::ALL
            .into_iter()
            .enumerate()
            .map(|(index, section)| {
                let (icon, name) = section.look();
                let desk = self.models.desk.clone();
                Button::icon(name, icon, name)
                    .key(format!("⌥{}", index + 1))
                    .selected(section == current)
                    .on_press(move |_, _, cx| {
                        desk.update(cx, |desk, cx| desk.open_section(section, cx));
                    })
            });
        div()
            .id("sections")
            .role(Role::Toolbar)
            .aria_label("Library sections")
            .flex()
            .flex_none()
            .gap(px(6.0))
            .px(px(12.0))
            .pt(px(8.0))
            .children(tabs)
    }

    fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.take().is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find by name"));
            cx.subscribe(&input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            })
            .detach();
            input.update(cx, |input, cx| input.focus(window, cx));
            self.search = Some(input);
        }
        cx.notify();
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
        Sort::ALL.map(entry).into()
    }

    /// What stands beside the name of the section.
    fn beside(&self, section: Section, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        match section {
            Section::Media => Some(self.media_tools(cx)),
            Section::Transcript => self.transcript.read(cx).fold(&self.transcript, window, cx),
            Section::Sound => Some(self.sounds.read(cx).kinds(cx)),
            _ => None,
        }
    }

    fn media_tools(&self, cx: &Context<Self>) -> AnyElement {
        let (find, sort) = (cx.entity(), cx.entity());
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
                Button::icon("sort-media", Icon::Sort, "Sort")
                    .icon_size(15.0)
                    .on_press(move |press, window, cx| {
                        let entries = Self::sort_entries(&sort, cx);
                        Popups::menu_under_right(press, entries, window, cx);
                    }),
            )
            .child(
                Button::icon("import-media", Icon::Plus, "Import files")
                    .on_press(move |_, window, cx| choose_files(&models, window, cx)),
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
        let wanted = self
            .search
            .as_ref()
            .map(|input| input.read(cx).value().to_lowercase())
            .unwrap_or_default();
        let media = board.project.media.iter();
        let fits = |media: &&Arc<Media>| media.name.to_lowercase().contains(&wanted);
        let mut media: Vec<Arc<Media>> = media.filter(fits).cloned().collect();
        let length = |media: &Media| frames_of(media);
        match self.sort {
            Sort::Added => {}
            Sort::Name => media.sort_by_key(|media| media.name.to_lowercase()),
            Sort::Length => media.sort_by(|a, b| length(b).total_cmp(&length(a))),
        }
        media
    }

    fn grid(&self, board: Arc<Board>, cx: &mut Context<Self>) -> AnyElement {
        let media = Rc::new(self.shown_media(&board, cx));
        if media.is_empty() {
            let text = match self.search {
                Some(_) => "Nothing has that name.",
                None => "Drop footage anywhere in the window, or press the plus.",
            };
            return note(text);
        }
        let room = self.width - 2.0 * SIDE + GAP;
        let columns = ((room / (TILE + GAP)).floor() as usize).max(1);
        let tile = room / columns as f32 - GAP;
        let rows = media.len().div_ceil(columns);
        let list = uniform_list(
            "media",
            rows,
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                let row = |row: usize| {
                    let from = row * columns;
                    let media = &media[from..(from + columns).min(media.len())];
                    let tiles: Vec<_> = media
                        .iter()
                        .map(|media| this.tile(&board, media, tile, cx))
                        .collect();
                    div()
                        .flex()
                        .gap(px(GAP))
                        .px(px(SIDE))
                        .h(px(tile * 9.0 / 16.0 + UNDER))
                        .children(tiles)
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
        let picture = match media.kind {
            MediaKind::Audio => None,
            _ => self
                .models
                .pictures
                .update(cx, |pictures, cx| pictures.poster(&media.id, cx)),
        };
        let is_blank = || {
            let pictures = self.models.pictures.read(cx);
            pictures.has_no_poster(&media.id)
        };
        let instead = match media.kind {
            MediaKind::Audio => Some(Icon::Sound),
            MediaKind::Image if is_blank() => Some(Icon::Generate),
            _ if is_blank() => Some(Icon::Media),
            _ => None,
        };
        let add = {
            let (models, media) = (self.models.clone(), media.clone());
            move |window: &mut Window, cx: &mut App| add_to_timeline(&models, &media, window, cx)
        };
        let (added, typed) = (add.clone(), add.clone());
        let menu = {
            let (models, media) = (self.models.clone(), media.clone());
            Rc::new(move |cx: &App| tile_menu(&models, &media, add.clone(), cx))
        };
        let pressed = menu.clone();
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
        let carried = picture.clone();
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
            .child(
                Button::icon(
                    SharedString::from(format!("add-{id}")),
                    Icon::Plus,
                    format!("Add {} at the playhead", media.name),
                )
                .height(theme::DENSE)
                .colour(theme::TEXT)
                .on_press(move |_, window, cx| added(window, cx)),
            )
            .child(
                Button::icon(
                    SharedString::from(format!("more-{id}")),
                    Icon::More,
                    format!("More for {}", media.name),
                )
                .height(theme::DENSE)
                .colour(theme::TEXT)
                .on_press(move |press, window, cx| {
                    Popups::menu_under(press, pressed(cx), window, cx);
                }),
            );
        let analysed = media_analysis::over(&self.models, media, cx);
        let length = length.filter(|_| analysed.is_none());
        let frame = div()
            .relative()
            .w_full()
            .h(px(width * 9.0 / 16.0))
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
            .children(length)
            .child(plus)
            .children(media_copies::badge(&self.copies, media, cx))
            .children(analysed)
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
        let chosen = id.clone();
        let carried = MediaDrag {
            media: media.clone(),
            picture: carried,
        };
        div()
            .id(id)
            .group(group)
            .role(Role::ListItem)
            .aria_label(match has_length {
                true => format!("{}, {}", media.name, clock(seconds)),
                false => media.name.clone(),
            })
            .aria_selected(is_chosen)
            .tab_index(0)
            .flex_none()
            .w(px(width))
            .rounded(theme::RADIUS_CLIP)
            .cursor_pointer()
            .focus_visible(ring)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.chosen = Some(chosen.clone());
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                cx.stop_propagation();
                Popups::menu_at(event.position, menu(cx), window, cx);
            })
            .on_drag(carried, |drag, grip, _, cx| {
                let drag = drag.clone();
                cx.new(|_| Carried { drag, grip })
            })
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" {
                    cx.stop_propagation();
                    typed(window, cx);
                }
            })
            .child(frame)
            .child(used_line(board, media))
            .child(
                words(media.name.clone(), theme::SMALL, theme::TEXT_2)
                    .truncate()
                    .pt(px(2.0)),
            )
            .into_any_element()
    }
}

fn tile_menu(
    models: &Models,
    media: &Media,
    add: impl Fn(&mut Window, &mut App) + 'static,
    cx: &App,
) -> Vec<Entry> {
    let mut entries = vec![Item::new("Add at the playhead", add).key("↩").into()];
    let analyses = media_analysis::entries(models, media, cx);
    if !analyses.is_empty() {
        entries.push(Entry::Line);
        entries.extend(analyses);
    }
    entries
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
    let playhead = models.transport.read(cx).frame();
    let photo = preferences(cx).photo_seconds;
    models.session.update(cx, |session, cx| {
        if let Some(board) = session.kept_board() {
            session.edit(add_media(&board, media, photo, playhead), window, cx);
        }
    });
}

pub fn choose_files(models: &Models, window: &mut Window, cx: &mut App) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: true,
        multiple: true,
        prompt: Some("Import".into()),
    });
    let models = models.clone();
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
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
        let search = self.search.clone().filter(|_| is_media).map(|input| {
            div()
                .px(px(SIDE - 4.0))
                .pb(px(8.0))
                .child(TextField::new("Find by name", &input).with_icon(Icon::Search))
        });
        let progress = self.models.imports.read(cx).progress(cx).map(reading);
        let board = self.models.session.read(cx).kept_board();
        let body = match (section, board) {
            (Section::Media, Some(board)) => self.grid(board, cx),
            (Section::Transcript, _) => self.transcript.clone().into_any_element(),
            (Section::Sound, _) => self.sounds.clone().into_any_element(),
            (Section::Generate, _) => self.generate.clone().into_any_element(),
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
            .child(self.tabs(cx))
            .child(Self::heading(name, self.beside(section, window, cx)))
            .children(progress.filter(|_| is_media))
            .children(search)
            .child(body)
    }
}
