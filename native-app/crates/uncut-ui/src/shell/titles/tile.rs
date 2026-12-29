//! One title to add: a click puts it at the playhead, a drag where it is let go.

use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement,
    MouseButton, ObjectFit, ParentElement as _, Pixels, Point, RenderImage, Role, SharedString,
    Stateful, StatefulInteractiveElement as _, Styled as _, StyledImage as _, Window, canvas, div,
    img, px,
};
use uncut_core::plan::{NewGraphic, PluginLooks};
use uncut_protocol::{PluginsAddComponent, WhichPlugin, call};

use super::catalogue::{Adds, Tile};
use super::samples::FPS;
use super::{GAP, PAGE, SIDE, TitleLibrary, place};
use crate::assets::Icon;
use crate::desk::Models;
use crate::parts::{Entry, Item, Popups, Tip, icon, leave_after_click, ring, words};
use crate::preferences::prefer;
use crate::session::Session;
use crate::theme;
use crate::timeline::incoming::{Carried, NewDrag};
use crate::timeline::plan::{New, Spot};

const LEAST: f32 = 112.0;
const STICKER: f32 = 48.0;

type Add = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

fn hide(id: &str, hides: bool, cx: &mut App) {
    let id = id.to_string();
    prefer(cx, |preferences| {
        preferences.hidden_titles.retain(|known| *known != id);
        if hides {
            preferences.hidden_titles.push(id);
        }
    });
}

/// A background with something chosen that it can lie under asks where it goes.
fn behind(models: &Models, new: &New, cx: &App) -> Option<String> {
    let session = models.session.read(cx);
    let chosen = session
        .selected
        .last()
        .filter(|_| *new == New::Background)?;
    let board = session.kept_board()?;
    board.desk().can_go_behind(chosen).then(|| chosen.clone())
}

fn add(models: Models, new: Arc<New>, looks: Arc<PluginLooks>) -> Add {
    Rc::new(move |at, window, cx| {
        let Some(chosen) = behind(&models, &new, cx) else {
            return place(&models, &new, &looks, &Spot::Usual, window, cx);
        };
        let entry = |name: &'static str, spot: Spot| -> Entry {
            let (models, new, looks) = (models.clone(), new.clone(), looks.clone());
            Item::new(name, move |window, cx| {
                place(&models, &new, &looks, &spot, window, cx)
            })
            .into()
        };
        let entries = vec![
            entry("Behind this", Spot::Behind(chosen)),
            entry("Whole edit", Spot::Usual),
        ];
        Popups::menu_at(at, entries, window, cx);
    })
}

/// The script of a plugin's component is copied into the project, then it goes on the timeline.
fn add_script(models: Models, id: String) -> Add {
    Rc::new(move |_, window, cx| {
        let client = models.session.read(cx).client.clone();
        let copied = call::<PluginsAddComponent>(&client, WhichPlugin { id: id.clone() });
        let (models, id) = (models.clone(), id.clone());
        window
            .spawn(cx, async move |cx| {
                let copied = copied.await;
                cx.update(|window, cx| match copied {
                    Ok(copied) => {
                        let new = New::Graphic(NewGraphic {
                            id_base: id.rsplit('.').next().unwrap_or("graphic").to_string(),
                            src: copied.src,
                            name: copied.name,
                            props: copied.props.as_object().cloned().unwrap_or_default(),
                        });
                        let looks = PluginLooks::new();
                        place(&models, &new, &looks, &Spot::Usual, window, cx);
                    }
                    Err(refusal) => models.session.update(cx, |_, cx| {
                        Session::say(refusal.message, window, cx);
                    }),
                })
                .ok();
            })
            .detach();
    })
}

impl TitleLibrary {
    fn columns(&self, least: f32) -> (usize, f32) {
        let room = (self.width - 2.0 * SIDE).max(least);
        let columns = (((room + GAP) / (least + GAP)).floor() as usize).max(1);
        let width = (room - GAP * (columns - 1) as f32) / columns as f32;
        (columns, width.floor())
    }

    pub(super) fn grid(
        &self,
        name: &'static str,
        tiles: &[Arc<Tile>],
        is_hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (_, width) = self.columns(LEAST);
        let tiles: Vec<_> = tiles
            .iter()
            .map(|tile| self.tile(tile, width, is_hidden, cx))
            .collect();
        sheet("group", name, GAP + 2.0)
            .children(tiles)
            .into_any_element()
    }

    pub(super) fn stickers(
        &self,
        name: &'static str,
        tiles: &[Arc<Tile>],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (_, width) = self.columns(STICKER);
        let shown = match self.unfolded.contains(name) {
            true => tiles,
            false => &tiles[..tiles.len().min(PAGE)],
        };
        let tiles: Vec<_> = shown
            .iter()
            .map(|tile| self.sticker(tile, width, cx))
            .collect();
        sheet("stickers", name, GAP)
            .children(tiles)
            .into_any_element()
    }

    /// Has the picture of a tile drawn once the tile is in sight.
    fn asks(&self, tile: &Arc<Tile>, cx: &App) -> Option<impl IntoElement + use<>> {
        let samples = self.samples.clone();
        let is_drawn = samples.read(cx).of(tile).is_some();
        let can_be_drawn = matches!(tile.adds, Adds::New(_));
        let tile = tile.clone();
        (can_be_drawn && !is_drawn).then(|| {
            let look = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
                if window.content_mask().bounds.intersects(&bounds) {
                    cx.defer(move |cx| samples.update(cx, |samples, cx| samples.ask(tile, cx)));
                }
            };
            canvas(look, |_, (), _, _| ()).absolute().inset_0()
        })
    }

    /// What a tile of either kind does.
    fn pressed(
        &self,
        tile: &Tile,
        picture: Option<&Arc<RenderImage>>,
        cx: &App,
    ) -> Stateful<gpui::Div> {
        let looks = self.extras.read(cx).looks.clone();
        let add = match &tile.adds {
            Adds::New(new) => add(self.models.clone(), new.clone(), looks.clone()),
            Adds::Script(id) => add_script(self.models.clone(), id.clone()),
        };
        let carried = match &tile.adds {
            Adds::New(new) => Some(NewDrag {
                new: new.clone(),
                looks,
                shows_after: match **new {
                    New::Text(_) | New::Background => 0.0,
                    New::Component(_) | New::Graphic(_) => tile.sample().0 / FPS,
                },
                name: tile.name.clone(),
                picture: picture.cloned(),
            }),
            Adds::Script(_) => None,
        };
        let from = tile.plugin.as_ref().map(|plugin| format!("From {plugin}"));
        let from = SharedString::from(from.unwrap_or_default());
        let label = SharedString::from(format!("Add {} at the playhead", tile.name.to_lowercase()));
        div()
            .id(tile.id.clone())
            .role(Role::Button)
            .aria_label(label.clone())
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(ring)
            .tooltip(Tip::view(label, from, None))
            .on_click(move |event, window, cx| {
                leave_after_click(window, cx);
                add(event.position(), window, cx);
            })
            .when_some(carried, |it, carried| {
                it.on_drag(carried, |drag, grip, _, cx| {
                    cx.new(|_| Carried::new_item(drag, grip))
                })
            })
    }

    fn tile(
        &self,
        tile: &Arc<Tile>,
        width: f32,
        is_hidden: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let picture = self.samples.read(cx).of(tile);
        let frame = frame(picture.as_ref(), 20.0)
            .children(self.asks(tile, cx))
            .w_full()
            .h(px((width * 9.0 / 16.0).round()));
        let menu = tile.can_be_hidden().then(|| {
            let label = if is_hidden {
                "Show in the section"
            } else {
                "Hide from the section"
            };
            let tile = tile.clone();
            move |event: &gpui::MouseDownEvent, window: &mut Window, cx: &mut App| {
                cx.stop_propagation();
                let id = tile.id.clone();
                let entry = Item::new(label, move |_, cx| hide(&id, !is_hidden, cx));
                let entries = vec![entry.into()];
                Popups::menu_of(tile.name.clone(), event.position, entries, window, cx);
            }
        });
        self.pressed(tile, picture.as_ref(), cx)
            .w(px(width))
            .rounded(theme::RADIUS_CLIP)
            .when(is_hidden, |it| it.opacity(0.6))
            .when_some(menu, |it, menu| it.on_mouse_down(MouseButton::Right, menu))
            .child(frame)
            .child(
                words(tile.name.clone(), theme::SMALL, theme::TEXT_2)
                    .truncate()
                    .pt(px(4.0)),
            )
            .into_any_element()
    }

    fn sticker(&self, tile: &Arc<Tile>, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let picture = self.samples.read(cx).of(tile);
        self.pressed(tile, picture.as_ref(), cx)
            .rounded(theme::RADIUS_CLIP)
            .child(
                frame(picture.as_ref(), 14.0)
                    .children(self.asks(tile, cx))
                    .size(px(width)),
            )
            .into_any_element()
    }
}

fn sheet(kind: &str, name: &'static str, gap: f32) -> Stateful<gpui::Div> {
    div()
        .id(SharedString::from(format!("{kind}-{name}")))
        .role(Role::Group)
        .aria_label(name)
        .flex()
        .flex_wrap()
        .gap_x(px(GAP))
        .gap_y(px(gap))
}

fn frame(picture: Option<&Arc<RenderImage>>, size: f32) -> gpui::Div {
    let picture = match picture {
        Some(picture) => img(picture.clone())
            .size_full()
            .rounded(theme::RADIUS_CLIP)
            .object_fit(ObjectFit::Contain)
            .into_any_element(),
        None => icon(Icon::Titles, size, theme::DISABLED).into_any_element(),
    };
    div()
        .relative()
        .rounded(theme::RADIUS_CLIP)
        .overflow_hidden()
        .bg(theme::RAISED)
        .hover(|style| style.bg(theme::HOVER))
        .flex()
        .items_center()
        .justify_center()
        .child(picture)
}
