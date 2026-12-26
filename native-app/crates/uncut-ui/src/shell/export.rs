//! The Export sheet: the picture at the playhead, the qualities and the file. Writing the film
//! arrives with the exporter.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Window, div, img, px,
};

use crate::assets::Icon;
use crate::commands::LATER;
use crate::desk::Models;
use crate::number::clock;
use crate::parts::{Button, Look as _, Popups, icon, ring, sheet_with, words};
use crate::theme;

struct Quality {
    name: &'static str,
    suits: &'static str,
    scale: f64,
}

const QUALITIES: [Quality; 3] = [
    Quality {
        name: "Draft",
        suits: "For a quick look",
        scale: 2.0 / 3.0,
    },
    Quality {
        name: "Standard",
        suits: "For sharing anywhere",
        scale: 1.0,
    },
    Quality {
        name: "High",
        suits: "The best copy",
        scale: 1.0,
    },
];
const PICTURE: (f32, f32) = (464.0, 261.0);
const CHOICES: f32 = 336.0;

/// What the sheet says about the project.
struct Film {
    name: SharedString,
    size: (f64, f64),
    fps: f64,
    seconds: f64,
}

struct Export {
    models: Models,
    quality: usize,
}

pub fn open(models: &Models, window: &mut Window, cx: &mut App) {
    if models.session.read(cx).open().is_none() {
        return;
    }
    let models = models.clone();
    let view = cx.new(|cx| {
        cx.observe(&models.pictures, |_, _, cx| cx.notify())
            .detach();
        Export { models, quality: 1 }
    });
    Popups::open_sheet(view.into(), window, cx);
}

impl Export {
    fn film(&self, cx: &App) -> Option<Film> {
        let session = self.models.session.read(cx);
        let board = session.kept_board()?;
        let canvas = &board.project.canvas;
        Some(Film {
            name: session.name(),
            size: (canvas.width, canvas.height),
            fps: board.fps,
            seconds: board.end / board.fps,
        })
    }

    fn picture(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let board = self.models.session.read(cx).kept_board();
        let frame = self.models.transport.read(cx).frame();
        let clip = board.as_ref().and_then(|board| {
            let lane = &board.lanes[board.main()?];
            let clips = lane.clips.iter();
            let under = clips.clone().find(|clip| clip.holds(frame));
            let clip = under.or(clips.last())?;
            let media = clip.media.as_ref()?.id.clone();
            let seconds = (clip.source_in + (frame - clip.start).max(0.0)) / board.fps;
            Some((media, seconds))
        });
        let picture = clip.and_then(|(media, seconds)| {
            self.models.pictures.update(cx, |pictures, cx| {
                pictures.frame(&media, seconds, PICTURE.1 as u32 * 2, cx)
            })
        });
        div()
            .w(px(PICTURE.0))
            .h(px(PICTURE.1))
            .rounded(theme::RADIUS_CLIP)
            .bg(theme::RAISED)
            .when_some(picture, |it, picture| {
                it.child(
                    img(picture)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded(theme::RADIUS_CLIP),
                )
            })
    }

    fn choice(&self, index: usize, film: &Film, cx: &mut Context<Self>) -> AnyElement {
        let Quality { name, suits, scale } = &QUALITIES[index];
        let (name, suits) = (*name, *suits);
        let is_chosen = index == self.quality;
        let lines = (film.size.0.min(film.size.1) * scale).round();
        let dot = div()
            .size(px(16.0))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(match is_chosen {
                true => theme::ACCENT,
                false => theme::CONTROL_OUTLINE,
            })
            .children(is_chosen.then(|| div().size(px(8.0)).rounded_full().bg(theme::ACCENT)));
        div()
            .id(name)
            .role(Role::RadioButton)
            .aria_label(format!("{name}, {lines}p"))
            .aria_selected(is_chosen)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(10.0))
            .h(px(46.0))
            .px(px(10.0))
            .rounded(theme::RADIUS_ROW)
            .cursor_pointer()
            .when(is_chosen, |it| it.bg(theme::ACTIVE))
            .when(!is_chosen, |it| it.hover(|style| style.bg(theme::HOVER)))
            .focus_visible(ring)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.quality = index;
                cx.notify();
            }))
            .child(dot)
            .child(
                div()
                    .flex_1()
                    .child(words(name, theme::BODY, theme::TEXT).font_weight(theme::MEDIUM))
                    .child(words(suits, theme::SMALL, theme::TEXT_2)),
            )
            .child(words(format!("{lines}p"), theme::SMALL, theme::TEXT).figures())
            .into_any_element()
    }

    fn file(film: &Film) -> impl IntoElement + use<> {
        div()
            .h(px(theme::MAIN))
            .px(px(12.0))
            .flex()
            .items_center()
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::RAISED)
            .child(words(film.name.clone(), theme::BODY, theme::TEXT))
            .child(words(".mp4", theme::BODY, theme::TEXT_2))
            .child(div().flex_1())
            .child(icon(Icon::Folder, 14.0, theme::TEXT_2))
            .child(words("Movies", theme::SMALL, theme::TEXT_2).pl(px(6.0)))
    }
}

impl Render for Export {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let film = self.film(cx).unwrap_or(Film {
            name: SharedString::default(),
            size: (0.0, 0.0),
            fps: 30.0,
            seconds: 0.0,
        });
        let choices: Vec<_> = (0..QUALITIES.len())
            .map(|index| self.choice(index, &film, cx))
            .collect();
        let range = div()
            .flex()
            .justify_between()
            .child(words("Whole timeline", theme::BODY, theme::TEXT).font_weight(theme::MEDIUM))
            .child(words(clock(film.seconds), theme::BODY, theme::TEXT_2).figures());
        let left = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(self.picture(cx))
            .child(range)
            .child(Self::file(&film));
        let right = div()
            .id("quality")
            .role(Role::RadioGroup)
            .aria_label("Quality")
            .w(px(CHOICES))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(choices);
        let content = div().flex().justify_between().child(left).child(right);
        let scale = QUALITIES[self.quality].scale;
        let side = |side: f64| (side * scale / 2.0).round() * 2.0;
        let note = format!(
            "{}×{}, {} fps, H.264",
            side(film.size.0),
            side(film.size.1),
            film.fps
        );
        let cancel = Button::quiet("cancel", "Cancel")
            .colour(theme::TEXT_2)
            .on_press(|_, window, cx| Popups::close_sheet(window, cx));
        let export = Button::primary("write", "Export")
            .height(theme::MAIN)
            .padding(32.0)
            .disabled(Some(LATER));
        sheet_with(
            "Export",
            880.0,
            Some(note.into()),
            content,
            vec![cancel.into_any_element(), export.into_any_element()],
        )
    }
}
