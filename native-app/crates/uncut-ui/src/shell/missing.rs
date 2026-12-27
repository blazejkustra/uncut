//! What the window says of files that are missing: a line in the library, a badge on their tiles and
//! the sheet that finds them.

use gpui::{
    AnyElement, AnyView, App, AppContext as _, Context, Entity, ExternalPaths,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render, Role,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use uncut_model::{Id, Media};
use uncut_protocol::MissingMedia;

use super::welcome::short_path;
use crate::assets::Icon;
use crate::away;
use crate::desk::Models;
use crate::exports::file_name;
use crate::missing::{Missing, count_words};
use crate::parts::{Button, Entry, Item, Popups, Tip, icon, sheet_with, words};
use crate::theme;

const WIDTH: f32 = 560.0;
const TALLEST: f32 = 336.0;

struct MissingSheet {
    missing: Entity<Missing>,
}

pub fn open(missing: &Entity<Missing>, window: &mut Window, cx: &mut App) {
    let view = view(missing, cx);
    Popups::open_sheet(view, window, cx);
}

/// Goes back to the sheet it was asked for in.
pub fn open_over(missing: &Entity<Missing>, window: &mut Window, cx: &mut App) {
    let view = view(missing, cx);
    Popups::open_over(view, window, cx);
}

fn view(missing: &Entity<Missing>, cx: &mut App) -> AnyView {
    missing.update(cx, |missing, _| missing.forget_search());
    let missing = missing.clone();
    let view = cx.new(|cx| {
        cx.observe(&missing, |_, _, cx| cx.notify()).detach();
        MissingSheet { missing }
    });
    view.into()
}

/// Asks for the file of one media, or for a folder.
fn choose(missing: &Entity<Missing>, media: Option<Id>, window: &mut Window, cx: &mut App) {
    let is_file = media.is_some();
    let chosen = away::choose(
        PathPromptOptions {
            files: is_file,
            directories: !is_file,
            multiple: false,
            prompt: Some(
                if is_file {
                    "Use this file"
                } else {
                    "Look here"
                }
                .into(),
            ),
        },
        window,
        cx,
    );
    let missing = missing.clone();
    window
        .spawn(cx, async move |cx| {
            let Some(paths) = chosen.await else {
                return;
            };
            let Some(path) = paths.first().map(|path| path.display().to_string()) else {
                return;
            };
            cx.update(|window, cx| {
                missing.update(cx, |missing, cx| missing.link(media, path, window, cx));
            })
            .ok();
        })
        .detach();
}

impl MissingSheet {
    fn row(&self, gone: &MissingMedia, cx: &Context<Self>) -> AnyElement {
        let missing = self.missing.read(cx);
        let wrong = missing.wrong.iter().find(|wrong| wrong.name == gone.name);
        let (under, ink) = match wrong {
            Some(wrong) => (wrong.message.clone(), theme::TEXT_2),
            None => (short_path(&gone.path, None), theme::TEXT_3),
        };
        let under = SharedString::from(under);
        let id = |part: &str| SharedString::from(format!("{part}-{}", gone.id));
        let (asks, takes) = (self.missing.clone(), self.missing.clone());
        let (asked, taken) = (gone.id.clone(), gone.id.clone());
        let find = Button::secondary(id("find"), "Find…")
            .named(format!("Find {}", gone.name))
            .disabled(missing.is_searching().then_some("Looking"))
            .on_press(move |_, window, cx| choose(&asks, Some(asked.clone()), window, cx));
        let text = div()
            .flex_1()
            .min_w_0()
            .child(words(gone.name.clone(), theme::BODY, theme::TEXT).truncate())
            .child(
                words(under.clone(), theme::SMALL, ink)
                    .truncate()
                    .text_ellipsis_middle(),
            );
        div()
            .id(id("missing"))
            .role(Role::ListItem)
            .aria_label(format!("{}, {under}", gone.name))
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.0))
            .h(px(52.0))
            .tooltip(Tip::view(
                gone.path.clone().into(),
                SharedString::default(),
                None,
            ))
            .on_drop(move |paths: &ExternalPaths, window, cx| {
                cx.stop_propagation();
                let Some(path) = paths.paths().first() else {
                    return;
                };
                let media = (!path.is_dir()).then(|| taken.clone());
                let takes = takes.clone();
                away::bring(vec![path.clone()], window, cx, move |paths, window, cx| {
                    let path = paths[0].display().to_string();
                    takes.update(cx, |missing, cx| missing.link(media, path, window, cx));
                });
            })
            .child(icon(Icon::Warning, 14.0, theme::WARNING))
            .child(text)
            .child(find)
            .into_any_element()
    }
}

impl Render for MissingSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let missing = self.missing.read(cx);
        let title = count_words(missing.gone().len());
        let note = match missing.is_searching() {
            true => Some("Looking…".into()),
            false => missing.note.clone(),
        };
        let help = "Uncut plays files from where they are. Choose the folder they were moved to, or \
                    drop it here.";
        let rows: Vec<_> = missing
            .gone()
            .iter()
            .map(|gone| self.row(gone, cx))
            .collect();
        let list = div()
            .id("missing-files")
            .role(Role::List)
            .aria_label("Missing files")
            .max_h(px(TALLEST))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows);
        let takes = self.missing.clone();
        let content = div()
            .id("missing-drop")
            .flex()
            .flex_col()
            .gap(px(12.0))
            .on_drop(move |paths: &ExternalPaths, window, cx| {
                cx.stop_propagation();
                if let Some(path) = paths.paths().first() {
                    let takes = takes.clone();
                    away::bring(vec![path.clone()], window, cx, move |paths, window, cx| {
                        takes.update(cx, |missing, cx| missing.link_any(&paths[0], window, cx));
                    });
                }
            })
            .child(words(help, theme::BODY, theme::TEXT_2).whitespace_normal())
            .child(list);
        let close = Button::secondary("later", "Not now")
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let asks = self.missing.clone();
        let look = Button::primary("look-in-folder", "Look in a folder…")
            .disabled(missing.is_searching().then_some("Looking"))
            .on_press(move |_, window, cx| choose(&asks, None, window, cx));
        sheet_with(
            title,
            WIDTH,
            note,
            content,
            vec![close.into_any_element(), look.into_any_element()],
        )
    }
}

/// Over the media in the library, as long as files are missing.
pub fn notice(models: &Models, cx: &App) -> Option<AnyElement> {
    let count = models.missing.read(cx).gone().len();
    if count == 0 {
        return None;
    }
    let text = SharedString::from(count_words(count));
    let missing = models.missing.clone();
    let find = Button::quiet("find-missing", "Find…")
        .named("Find the missing files")
        .height(theme::DENSE)
        .on_press(move |_, window, cx| open(&missing, window, cx));
    let line = div()
        .id("missing-notice")
        .role(Role::Status)
        .aria_label(text.clone())
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.0))
        .mx(px(12.0))
        .mb(px(8.0))
        .h(px(32.0))
        .pl(px(8.0))
        .pr(px(4.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::RAISED)
        .child(icon(Icon::Warning, 14.0, theme::WARNING))
        .child(
            words(text, theme::SMALL, theme::TEXT)
                .flex_1()
                .min_w_0()
                .truncate(),
        )
        .child(find);
    Some(line.into_any_element())
}

/// Lies over the picture of a media whose file is missing.
pub fn badge(models: &Models, media: &Media, cx: &App) -> Option<AnyElement> {
    if !models.missing.read(cx).is_gone(&media.id) {
        return None;
    }
    let place = format!("{} isn't where it was.", file_name(&media.path));
    let badge = div()
        .id(SharedString::from(format!("gone-{}", media.id)))
        .role(Role::Status)
        .aria_label(format!("Missing. {place}"))
        .tooltip(Tip::view(place.into(), SharedString::default(), None))
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .rounded(theme::RADIUS_CLIP)
        .bg(theme::faded(0x000000, 0.85))
        .child(icon(Icon::Warning, 13.0, theme::WARNING))
        .child(words("Missing", theme::SMALL, theme::TEXT));
    Some(badge.into_any_element())
}

/// In the menu of such a media.
pub fn entries(models: &Models, media: &Media, cx: &App) -> Vec<Entry> {
    if !models.missing.read(cx).is_gone(&media.id) {
        return Vec::new();
    }
    let (missing, id) = (models.missing.clone(), media.id.clone());
    let find = Item::new("Find the file…", move |window, cx| {
        choose(&missing, Some(id.clone()), window, cx);
    });
    vec![find.into(), Entry::Line]
}
