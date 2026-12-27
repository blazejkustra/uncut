//! What is dragged onto the lanes from elsewhere: a media of the library, or files.

use std::sync::Arc;

use gpui::{
    Context, IntoElement, ObjectFit, ParentElement as _, Pixels, Point, Render, RenderImage,
    SharedString, Styled as _, StyledImage as _, Window, div, img, prelude::FluentBuilder as _, px,
};
use uncut_core::plan::LibrarySound;
use uncut_model::Media;

use super::board::Board;
use super::drag::Note;
use super::plan::{Drop, Plan, Planned, Snap, drop_media, drop_sound};
use crate::assets::Icon;
use crate::number;
use crate::parts::{icon, shadow, words};
use crate::sounds::Sound;
use crate::theme;

#[derive(Clone)]
pub struct MediaDrag {
    pub media: Arc<Media>,
    pub picture: Option<Arc<RenderImage>>,
}

/// A sound of the library that isn't in the project yet.
#[derive(Clone)]
pub struct SoundDrag {
    pub sound: Arc<Sound>,
    pub planned: Arc<LibrarySound>,
}

/// The sound under the pointer while it is dragged.
pub struct CarriedSound {
    pub name: SharedString,
    pub grip: Point<Pixels>,
}

impl Render for CarriedSound {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let name = words(self.name.clone(), theme::SMALL, theme::TEXT).truncate();
        div()
            .relative()
            .left(self.grip.x + px(12.0))
            .top(self.grip.y - px(40.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .max_w(px(200.0))
                    .h(px(28.0))
                    .px(px(8.0))
                    .rounded(theme::RADIUS_CONTROL)
                    .bg(theme::POPOVER)
                    .opacity(0.85)
                    .shadow(vec![shadow(8.0, 24.0, 0.45)])
                    .child(icon(Icon::Sound, 14.0, theme::TEXT_2))
                    .child(name),
            )
    }
}

/// The media under the pointer while it is dragged.
pub struct Carried {
    pub drag: MediaDrag,
    /// Where in the tile it was taken.
    pub grip: Point<Pixels>,
}

const CARRIED: (f32, f32) = (96.0, 54.0);

impl Render for Carried {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let frame = div()
            .w(px(CARRIED.0))
            .h(px(CARRIED.1))
            .rounded(theme::RADIUS_CLIP)
            .overflow_hidden()
            .bg(theme::RAISED)
            .flex()
            .items_center()
            .justify_center()
            .map(|it| match self.drag.picture.clone() {
                Some(picture) => it.child(
                    img(picture)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded(theme::RADIUS_CLIP),
                ),
                None => it.child(icon(Icon::Sound, 18.0, theme::TEXT_2)),
            });
        let name = words(self.drag.media.name.clone(), theme::TINY, theme::TEXT);
        div()
            .relative()
            .left(self.grip.x + px(12.0))
            .top(self.grip.y - px(CARRIED.1 + 34.0))
            .child(
                div()
                    .w(px(CARRIED.0 + 8.0))
                    .p(px(4.0))
                    .rounded(theme::RADIUS_CONTROL)
                    .bg(theme::POPOVER)
                    .opacity(0.85)
                    .shadow(vec![shadow(8.0, 24.0, 0.45)])
                    .child(frame)
                    .child(name.pt(px(3.0)).px(px(2.0)).truncate()),
            )
    }
}

/// Where it would land right now.
pub struct Incoming {
    pub carried: What,
    pub pointer: Point<Pixels>,
    pub drop: Drop,
    pub plan: Option<Planned>,
}

#[derive(Clone)]
pub enum What {
    Media(Arc<Media>),
    Sound(SoundDrag),
    Files(usize),
}

impl What {
    pub fn plan(
        &self,
        board: &Board,
        photo: f64,
        start: f64,
        drop: Drop,
        snap: Option<&Snap>,
    ) -> Planned {
        match self {
            Self::Media(media) => drop_media(board, media, photo, start, drop, snap),
            Self::Sound(drag) => drop_sound(board, &drag.planned, start, drop, snap),
            Self::Files(_) => {
                let hit = snap.and_then(|snap| snap.nearest([start]));
                Ok(Plan {
                    snapped: Some(hit.map_or(start.round(), |hit| hit.at)),
                    ..Plan::default()
                })
            }
        }
    }
}

impl Incoming {
    pub fn good_plan(&self) -> Option<&Plan> {
        self.plan.as_ref()?.as_ref().ok()
    }

    pub fn note(&self, fps: f64) -> Option<Note> {
        let plan = match self.plan.as_ref()? {
            Ok(plan) => plan,
            Err(reason) => return Some(Note::problem(reason)),
        };
        let at = |frame: f64| number::timecode_text(frame, fps);
        match &self.carried {
            What::Media(_) | What::Sound(_) => {
                let ghost = plan.ghosts.first()?;
                let length = number::seconds(ghost.duration / fps);
                Some(Note::change(at(ghost.start), Some(length)))
            }
            What::Files(count) => {
                let files = match count {
                    1 => "1 file".to_string(),
                    count => format!("{count} files"),
                };
                Some(Note::change(files, Some(at(plan.snapped?))))
            }
        }
    }
}
