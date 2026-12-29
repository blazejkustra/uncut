//! The library's Titles: text styles, drawn elements, backgrounds and stickers to put on the film.

mod catalogue;
mod extras;
mod samples;
mod tile;

use std::collections::HashSet;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use gpui_kit::component::input::{InputEvent, InputState};
use uncut_core::plan::PluginLooks;

use self::catalogue::{Group, STICKERS, TILES, Tile, found_stickers};
use self::extras::Extras;
use self::samples::Samples;
use crate::assets::Icon;
use crate::desk::{Models, Section};
use crate::parts::{Button, Scrollbar, Select, TextField, words};
use crate::preferences::{new_lengths, on_preferences, preferences};
use crate::session::Switched;
use crate::theme;
use crate::timeline::plan::{New, Spot, add_new};

const SIDE: f32 = 16.0;
const GAP: f32 = 8.0;
/// How many stickers of a group show before "More".
const PAGE: usize = 48;

pub struct TitleLibrary {
    models: Models,
    input: Entity<InputState>,
    samples: Entity<Samples>,
    extras: Entity<Extras>,
    only: Option<Group>,
    /// The groups of stickers of which all show.
    unfolded: HashSet<&'static str>,
    shows_hidden: bool,
    width: f32,
    scroll: ScrollHandle,
}

/// Puts a new item on the timeline at the playhead.
pub fn place(
    models: &Models,
    new: &New,
    looks: &PluginLooks,
    spot: &Spot,
    window: &mut Window,
    cx: &mut App,
) {
    let playhead = models.transport.read(cx).frame();
    let Some(board) = models.session.read(cx).kept_board() else {
        return;
    };
    let lengths = new_lengths(cx);
    let added = add_new(&board, new, looks, playhead, spot, lengths);
    let planned = added.map(|(plan, _)| plan);
    models
        .session
        .update(cx, |session, cx| session.edit(planned, window, cx));
}

impl TitleLibrary {
    pub fn new(models: Models, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let artwork = models.pictures.read(cx).artwork();
        let samples = cx.new(|_| Samples::new(artwork));
        let extras = cx.new(|cx| Extras::new(&models.session, cx));
        cx.observe(&extras, |this, extras, cx| {
            let looks = extras.read(cx).looks.clone();
            this.samples
                .update(cx, |samples, cx| samples.follow_looks(looks, cx));
            cx.notify();
        })
        .detach();
        cx.observe(&samples, |_, _, cx| cx.notify()).detach();
        cx.observe(&models.session, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(
            &models.session,
            window,
            |this, _, _: &Switched, window, cx| {
                this.show_all_again(window, cx);
            },
        )
        .detach();
        on_preferences(cx, |_, cx| cx.notify());
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search titles"));
        cx.subscribe(&input, |this, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.scroll.set_offset(gpui::Point::default());
                cx.notify();
            }
        })
        .detach();
        Self {
            models,
            input,
            samples,
            extras,
            only: None,
            unfolded: HashSet::new(),
            shows_hidden: false,
            width: 0.0,
            scroll: ScrollHandle::new(),
        }
    }

    fn show_all_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.only = None;
        self.unfolded.clear();
        self.scroll.set_offset(gpui::Point::default());
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    pub fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            cx.notify();
        }
    }

    #[cfg(feature = "driver")]
    pub fn is_waiting(&self, cx: &App) -> bool {
        self.samples.read(cx).is_waiting() || self.extras.read(cx).is_reading()
    }

    fn typed(&self, cx: &App) -> SharedString {
        self.input.read(cx).value().trim().to_string().into()
    }

    /// Everything but the stickers.
    fn tiles(&self, cx: &App) -> Vec<Arc<Tile>> {
        let of_plugins = &self.extras.read(cx).tiles;
        TILES.iter().chain(of_plugins).cloned().collect()
    }

    fn groups_here(&self, cx: &App) -> Vec<Group> {
        let mut added = self.extras.read(cx).tiles.iter();
        let has_plugins = added.any(|tile| tile.group == Group::Plugins);
        let all = Group::ALL.into_iter();
        all.filter(|group| *group != Group::Plugins || has_plugins)
            .collect()
    }

    /// Which group shows, beside the name of the section.
    pub fn groups(this: &Entity<Self>, cx: &App) -> AnyElement {
        let library = this.read(cx);
        let groups = library.groups_here(cx);
        let mut all = groups.iter();
        let chosen = all.position(|group| Some(*group) == library.only);
        let names = groups.iter().map(|group| group.name());
        let names: Vec<_> = std::iter::once("All sections").chain(names).collect();
        let this = this.clone();
        let select = Select::new(
            "title-group",
            "Section",
            names,
            Some(chosen.map_or(0, |index| index + 1)),
            move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.only = index.checked_sub(1).map(|index| groups[index]);
                    this.scroll.set_offset(gpui::Point::default());
                    cx.notify();
                });
            },
        );
        div().mr(px(7.0)).child(select).into_any_element()
    }

    fn heading(group: Group) -> AnyElement {
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(36.0))
            .child(Self::titled(
                "group",
                group.name(),
                theme::BODY,
                theme::TEXT_2,
            ))
            .into_any_element()
    }

    fn titled(kind: &str, name: &'static str, size: theme::Type, colour: gpui::Rgba) -> AnyElement {
        words(name, size, colour)
            .id(SharedString::from(format!("{kind}-heading-{name}")))
            .role(Role::Heading)
            .aria_label(name)
            .into_any_element()
    }

    fn group(&self, group: Group, hidden: &[String], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let heading = Self::heading(group);
        if group == Group::Stickers {
            let sheets = STICKERS.iter().flat_map(|(name, tiles)| {
                let label = Self::titled("stickers", name, theme::SMALL, theme::TEXT_3);
                let label = div()
                    .pt(px(10.0))
                    .pb(px(6.0))
                    .child(label)
                    .into_any_element();
                [
                    Some(label),
                    Some(self.stickers(name, tiles, cx)),
                    self.more(name, tiles.len(), cx),
                ]
            });
            return std::iter::once(heading).chain(sheets.flatten()).collect();
        }
        let mut shown = self.tiles(cx);
        shown.retain(|tile| tile.group == group && !hidden.iter().any(|id| *id == *tile.id));
        match shown.is_empty() {
            true => Vec::new(),
            false => vec![heading, self.grid(group.name(), &shown, false, cx)],
        }
    }

    fn more(&self, group: &'static str, count: usize, cx: &Context<Self>) -> Option<AnyElement> {
        if count <= PAGE || self.unfolded.contains(group) {
            return None;
        }
        let this = cx.entity();
        let more = Button::quiet(
            SharedString::from(format!("more-{group}")),
            format!("More ({})", count - PAGE),
        )
        .size(theme::SMALL)
        .on_press(move |_, _, cx| {
            this.update(cx, |this, cx| {
                this.unfolded.insert(group);
                cx.notify();
            });
        });
        Some(div().flex().child(more).into_any_element())
    }

    fn found(&self, query: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut tiles = self.tiles(cx);
        tiles.retain(|tile| tile.fits(query));
        let stickers = found_stickers(query);
        if tiles.is_empty() && stickers.is_empty() {
            let nothing = words(
                format!("Nothing here is called \u{201c}{query}\u{201d}."),
                theme::SMALL,
                theme::TEXT_3,
            );
            return vec![nothing.whitespace_normal().pt(px(8.0)).into_any_element()];
        }
        let mut all = Vec::new();
        if !tiles.is_empty() {
            all.push(self.grid("Found", &tiles, false, cx));
        }
        if !stickers.is_empty() {
            all.push(Self::heading(Group::Stickers));
            all.push(self.stickers("found", &stickers, cx));
            all.extend(self.more("found", stickers.len(), cx));
        }
        all
    }

    fn hidden(
        &self,
        hidden: &[String],
        only: Option<Group>,
        is_open: bool,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut tiles = self.tiles(cx);
        tiles.retain(|tile| only.is_none_or(|only| tile.group == only));
        tiles.retain(|tile| hidden.iter().any(|id| *id == *tile.id));
        if tiles.is_empty() {
            return Vec::new();
        }
        let shows = is_open || self.shows_hidden;
        let icon = if shows {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let this = cx.entity();
        let toggle = Button::quiet("hidden-titles", format!("Hidden ({})", tiles.len()))
            .with_icon(icon)
            .on_press(move |_, _, cx| {
                this.update(cx, |this, cx| {
                    this.shows_hidden = !shows;
                    cx.notify();
                });
            });
        let toggle = div().flex().pt(px(10.0)).child(toggle).into_any_element();
        let grid = shows.then(|| self.grid("Hidden", &tiles, true, cx));
        std::iter::once(toggle).chain(grid).collect()
    }
}

impl Render for TitleLibrary {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_shown = self.models.desk.read(cx).section == Section::Titles;
        let board = self.models.session.read(cx).kept_board();
        if let Some(board) = board.filter(|_| is_shown) {
            let theme = board.project.theme.clone();
            self.samples
                .update(cx, |samples, cx| samples.follow(theme.as_ref(), cx));
            self.extras.update(cx, Extras::read_once);
        }
        let query = self.typed(cx);
        let hidden = preferences(cx).hidden_titles.clone();
        let body = match (is_shown, query.is_empty(), self.only) {
            (false, ..) => Vec::new(),
            (_, false, _) => self.found(&query, cx),
            (_, _, Some(only)) => {
                let mut all = self.group(only, &hidden, cx);
                let is_empty = all.is_empty();
                all.extend(self.hidden(&hidden, Some(only), is_empty, cx));
                all
            }
            _ => {
                let mut all = Vec::new();
                for group in Group::ALL {
                    all.extend(self.group(group, &hidden, cx));
                }
                all.extend(self.hidden(&hidden, None, false, cx));
                all
            }
        };
        let field = TextField::new("Search titles", &self.input).with_icon(Icon::Search);
        let list = div()
            .id("titles")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(SIDE))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .children(body);
        div()
            .id("title-library")
            .role(Role::Group)
            .aria_label("Titles")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(div().flex_none().px(px(SIDE)).pb(px(4.0)).child(field))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .map(|it| it.child(list))
                    .child(Scrollbar::new("titles-bar", &self.scroll)),
            )
    }
}
