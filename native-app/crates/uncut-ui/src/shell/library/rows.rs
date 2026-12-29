//! The media as a list, and the frame of a video under the pointer.

use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, HitboxBehavior, InteractiveElement as _,
    IntoElement, MouseMoveEvent, ObjectFit, ParentElement as _, Pixels, RenderImage, SharedString,
    Styled as _, StyledImage as _, canvas, div, fill, img, point, px, size,
};
use uncut_model::{Media, MediaKind};

use super::{Library, SIDE, frames_of};
use crate::assets::Icon;
use crate::glimpse::Glimpse;
use crate::number::clock;
use crate::parts::{Look as _, icon, words};
use crate::shell::media_wave;
use crate::theme;
use crate::timeline::board::Board;

pub const ROW: f32 = 44.0;
const PICTURE: (f32, f32) = (57.0, 32.0);
/// How many frames of a video the pointer goes through from edge to edge.
const FRAMES: f64 = 48.0;
const FRAME_HEIGHT: u32 = 160;

/// The media under the pointer, and how far along it.
#[derive(Clone, PartialEq)]
pub struct Scrub {
    media: SharedString,
    part: f64,
}

impl Scrub {
    pub fn is_in(&self, board: &Board) -> bool {
        let mut media = board.project.media.iter();
        media.any(|media| *media.id == *self.media)
    }
}

impl Library {
    fn scrub(&mut self, media: &Arc<Media>, part: Option<f64>, cx: &mut Context<Self>) {
        let was_here = self.scrub.as_ref().is_some_and(|it| *it.media == *media.id);
        let next = part.map(|part| Scrub {
            media: media.id.clone().into(),
            part: (part * FRAMES).round() / FRAMES,
        });
        if (next.is_some() || was_here) && next != self.scrub {
            self.scrub = next;
            self.show_large(media, cx);
            cx.notify();
        }
    }

    /// The viewer shows the frame too, while nothing plays and the media isn't open in it.
    fn show_large(&self, media: &Arc<Media>, cx: &mut Context<Self>) {
        let transport = self.models.transport.read(cx);
        let is_open = transport
            .source()
            .is_some_and(|source| source.media.id == media.id);
        let can_look = !transport.runs() && !is_open && !self.models.popups.read(cx).is_open();
        let (frame, fps) = (self.skimmed(media).filter(|_| can_look), transport.fps());
        self.models.glimpse.update(cx, |glimpse, cx| match frame {
            Some(frame) => glimpse.look(media, frame, fps, cx),
            None => glimpse.leave(cx),
        });
    }

    /// Nothing is under the pointer any more, though it didn't move.
    pub(super) fn forget_scrub(&mut self, cx: &mut Context<Self>) {
        if self.scrub.take().is_some() {
            cx.notify();
        }
        self.models.glimpse.update(cx, Glimpse::close);
    }

    /// The frame of a media under the pointer.
    pub(super) fn skimmed(&self, media: &Media) -> Option<f64> {
        let scrub = self.scrub.as_ref();
        let scrub = scrub.filter(|scrub| *scrub.media == *media.id)?;
        Some((scrub.part * (frames_of(media) - 1.0)).round())
    }

    /// The frame of the video under the pointer.
    pub(super) fn scrubbed(
        &self,
        board: &Board,
        media: &Media,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        let seconds = self.skimmed(media)? / board.fps;
        self.models.pictures.update(cx, |pictures, cx| {
            pictures.frame(&media.id, seconds, FRAME_HEIGHT, cx)
        })
    }

    /// Goes over the picture of a video. A line shows where in it the pointer is.
    pub(super) fn scrubber(
        &self,
        media: &Arc<Media>,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if media.kind != MediaKind::Video || frames_of(media) < 2.0 {
            return None;
        }
        let media = media.clone();
        let scrub = self.scrub.as_ref();
        let scrub = scrub.filter(|scrub| *scrub.media == *media.id);
        let part = scrub.map(|scrub| scrub.part as f32);
        let this = cx.entity();
        let over = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, _| {
                if let Some(part) = part {
                    let x = bounds.left() + bounds.size.width * part;
                    let line =
                        Bounds::new(point(x, bounds.top()), size(px(1.0), bounds.size.height));
                    window.paint_quad(fill(line, theme::WHITE));
                }
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && !event.dragging() {
                        let is_over = hitbox.is_hovered(window) && !cx.has_active_drag();
                        let part = is_over.then(|| part_at(bounds, event.position.x));
                        this.update(cx, |this, cx| this.scrub(&media, part, cx));
                    }
                });
            },
        );
        Some(over.absolute().inset_0().size_full())
    }

    pub(super) fn row(
        &self,
        board: &Arc<Board>,
        media: &Arc<Media>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let poster = self.poster(media, cx);
        let shown = self.scrubbed(board, media, cx).or_else(|| poster.clone());
        let is_chosen = self.chosen.as_deref() == Some(media.id.as_str());
        let sign = match media.kind {
            MediaKind::Audio => Icon::Sound,
            MediaKind::Image => Icon::Generate,
            _ => Icon::Media,
        };
        let wave = media_wave::over(&self.models, media, poster.as_deref(), cx);
        let picture = div()
            .relative()
            .flex_none()
            .w(px(PICTURE.0))
            .h(px(PICTURE.1))
            .rounded(theme::RADIUS_CLIP)
            .overflow_hidden()
            .bg(theme::RAISED)
            .flex()
            .items_center()
            .justify_center()
            .map(|it| match shown {
                Some(picture) => it.child(
                    img(picture)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded(theme::RADIUS_CLIP),
                ),
                None if wave.is_some() => it,
                None => it.child(icon(sign, 16.0, theme::TEXT_3)),
            })
            .children(wave)
            .children(self.scrubber(media, cx));
        let seconds = frames_of(media) / board.fps;
        let has_length = seconds > 0.0 && media.kind != MediaKind::Image;
        let uses = board.clips_with(&media.id).count();
        let about = match uses {
            0 => what(media),
            1 => format!("{}, used once", what(media)),
            uses => format!("{}, used {uses} times", what(media)),
        };
        let group = SharedString::from(format!("row-{}", media.id));
        let names = div()
            .flex_1()
            .min_w_0()
            .child(words(media.name.clone(), theme::SMALL, theme::TEXT).file_name())
            .child(words(about, theme::TINY, theme::TEXT_3).truncate());
        let marks = self.marks(media, cx);
        let length = has_length.then(|| {
            words(clock(seconds), theme::TINY, theme::TEXT_2)
                .figures()
                .flex_none()
                .group_hover(group.clone(), |style| style.invisible())
        });
        let acts = div()
            .absolute()
            .right(px(2.0))
            .flex()
            .rounded(theme::RADIUS_CONTROL)
            .invisible()
            .group_hover(group.clone(), |style| style.visible())
            .children(self.acts(media, cx));
        self.holding(board, media, poster, cx)
            .group(group)
            .w_full()
            .h(px(ROW))
            .px(px(SIDE - 6.0))
            .child(
                div()
                    .relative()
                    .size_full()
                    .px(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .rounded(theme::RADIUS_CONTROL)
                    .when(is_chosen, |it| it.bg(theme::RAISED))
                    .hover(|it| it.bg(theme::HOVER))
                    .child(picture)
                    .child(names)
                    .children(marks)
                    .children(length)
                    .child(acts),
            )
            .into_any_element()
    }
}

fn part_at(bounds: Bounds<Pixels>, x: Pixels) -> f64 {
    f64::from((x - bounds.left()) / bounds.size.width).clamp(0.0, 1.0)
}

fn what(media: &Media) -> String {
    let probe = media.probe.as_ref();
    let sides = probe.and_then(|probe| Some((probe.width?, probe.height?)));
    match (media.kind, sides) {
        (MediaKind::Audio, _) => "Sound".to_string(),
        (_, Some((width, height))) => format!("{width} \u{d7} {height}"),
        (MediaKind::Image, None) => "Picture".to_string(),
        _ => "Video".to_string(),
    }
}
