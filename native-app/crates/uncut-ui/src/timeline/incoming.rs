//! What is dragged onto the lanes from elsewhere: a media or a title of the library, or files.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    Context, Global, IntoElement, ObjectFit, ParentElement as _, Pixels, Point, Render,
    RenderImage, SharedString, Styled as _, StyledImage as _, Window, div, img,
    prelude::FluentBuilder as _, px,
};
use uncut_core::plan::{DefaultLengths, LibrarySound, MediaPart, PluginLooks};
use uncut_media::probe::kind_by_name;
use uncut_model::{Media, MediaKind};

use super::applied::Applied;
use super::board::Board;
use super::drag::Note;
use super::plan::{
    Drop, New, Plan, Planned, Snap, drop_media, drop_new, drop_sound, start_of_files,
};
use crate::assets::Icon;
use crate::number;
use crate::parts::{icon, shadow, words};
use crate::sounds::Sound;
use crate::theme;

#[derive(Clone)]
pub struct MediaDrag {
    pub media: Arc<Media>,
    /// Only this stretch of it.
    pub part: Option<MediaPart>,
    pub picture: Option<Arc<RenderImage>>,
}

/// A sound of the library that isn't in the project yet.
#[derive(Clone)]
pub struct SoundDrag {
    pub sound: Arc<Sound>,
    pub planned: Arc<LibrarySound>,
}

/// A tile of the Titles section.
#[derive(Clone)]
pub struct NewDrag {
    pub new: Arc<New>,
    pub looks: Arc<PluginLooks>,
    /// Seconds after which it has moved in.
    pub shows_after: f64,
    pub name: SharedString,
    pub picture: Option<Arc<RenderImage>>,
}

/// A tile of the Effects section.
#[derive(Clone)]
pub struct EffectDrag {
    pub applied: Applied,
    pub picture: Option<Arc<RenderImage>>,
}

/// The picture shows what is dragged, so nothing hides it there.
pub struct InPicture(pub bool);

impl Global for InPicture {}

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

/// The tile under the pointer while it is dragged.
pub struct Carried {
    pub name: SharedString,
    pub picture: Option<Arc<RenderImage>>,
    /// In place of a picture.
    pub icon: Icon,
    /// Where in the tile it was taken.
    pub grip: Point<Pixels>,
}

impl Carried {
    pub fn media(drag: &MediaDrag, grip: Point<Pixels>) -> Self {
        Self {
            name: drag.media.name.clone().into(),
            picture: drag.picture.clone(),
            icon: Icon::Sound,
            grip,
        }
    }

    pub fn effect(drag: &EffectDrag, grip: Point<Pixels>) -> Self {
        Self {
            name: drag.applied.name().to_string().into(),
            picture: drag.picture.clone(),
            icon: Icon::Effects,
            grip,
        }
    }

    pub fn new_item(drag: &NewDrag, grip: Point<Pixels>) -> Self {
        Self {
            name: drag.name.clone(),
            picture: drag.picture.clone(),
            icon: Icon::Titles,
            grip,
        }
    }
}

const CARRIED: (f32, f32) = (96.0, 54.0);

impl Render for Carried {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if cx.try_global::<InPicture>().is_some_and(|it| it.0) {
            return div();
        }
        let frame = div()
            .w(px(CARRIED.0))
            .h(px(CARRIED.1))
            .rounded(theme::RADIUS_CLIP)
            .overflow_hidden()
            .bg(theme::RAISED)
            .flex()
            .items_center()
            .justify_center()
            .map(|it| match self.picture.clone() {
                Some(picture) => it.child(
                    img(picture)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .rounded(theme::RADIUS_CLIP),
                ),
                None => it.child(icon(self.icon, 18.0, theme::TEXT_2)),
            });
        let name = words(self.name.clone(), theme::TINY, theme::TEXT);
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
    Media(Arc<Media>, Option<MediaPart>),
    Sound(SoundDrag),
    New(NewDrag),
    /// With the seconds of a new transition.
    Effect(Applied, Option<f64>),
    /// How many, and what the first of them is.
    Files(usize, Option<MediaKind>),
    Link,
}

impl What {
    pub fn files(paths: &[PathBuf]) -> Self {
        let kind = paths.iter().find_map(|path| kind_by_name(path));
        Self::Files(paths.len(), kind)
    }

    pub fn plan(
        &self,
        board: &Board,
        lengths: DefaultLengths,
        start: f64,
        drop: Drop,
        snap: Option<&Snap>,
    ) -> Planned {
        match self {
            Self::Media(media, part) => {
                drop_media(board, media, *part, lengths.still, start, drop, snap)
            }
            Self::Sound(drag) => drop_sound(board, &drag.planned, start, drop, snap),
            Self::Effect(applied, seconds) => applied.drop_on(board, drop, start, *seconds),
            Self::New(drag) => drop_new(board, &drag.new, &drag.looks, start, snap, lengths),
            Self::Files(_, Some(kind)) => start_of_files(board, *kind, start, drop, snap),
            Self::Files(_, None) | Self::Link => {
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
            What::Media(..) | What::Sound(_) | What::New(_) => {
                let ghost = plan.ghosts.first()?;
                let length = match &plan.note {
                    Some(_) => "Only its sound".to_string(),
                    None => number::seconds(ghost.duration / fps),
                };
                Some(Note::change(at(ghost.start), Some(length)))
            }
            What::Effect(applied, _) => Some(Note::change(applied.name().to_string(), None)),
            What::Link => Some(Note::change("Link".to_string(), Some(at(plan.snapped?)))),
            What::Files(count, _) => {
                let files = match count {
                    1 => "1 file".to_string(),
                    count => format!("{count} files"),
                };
                Some(Note::change(files, Some(at(plan.snapped?))))
            }
        }
    }
}
