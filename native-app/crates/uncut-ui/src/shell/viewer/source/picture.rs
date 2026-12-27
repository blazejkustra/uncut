//! What lies over the picture of a media: a press plays it, a pull takes it to the timeline. A
//! sound is drawn as its wave.

use std::sync::Arc;

use gpui::{
    AnyElement, AppContext as _, Bounds, Context, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Pixels, Render, Role, StatefulInteractiveElement as _,
    Styled as _, Window, canvas, div, fill, point, px, size,
};
use uncut_model::MediaKind;

use crate::desk::Models;
use crate::host::Peaks;
use crate::parts::go_home;
use crate::theme;
use crate::timeline::incoming::{Carried, MediaDrag};

/// From one bar of the wave to the next, and how wide it is.
const STEP: f32 = 3.0;
const BAR: f32 = 2.0;

pub struct SourcePicture {
    models: Models,
}

impl SourcePicture {
    pub fn new(models: Models, cx: &mut Context<Self>) -> Self {
        let mut was_open = false;
        cx.observe(&models.transport, move |_, transport, cx| {
            let is_open = transport.read(cx).source().is_some();
            if is_open || was_open {
                cx.notify();
            }
            was_open = is_open;
        })
        .detach();
        cx.observe(&models.pictures, |this, _, cx| {
            if this.models.transport.read(cx).source().is_some() {
                cx.notify();
            }
        })
        .detach();
        Self { models }
    }
}

/// The loudest part of what each bar stands for, with the part before the playhead in the accent.
pub fn wave(peaks: Peaks, seconds: f64, heard: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |area: Bounds<Pixels>, (), window, _| {
            let (width, height) = (f32::from(area.size.width), f32::from(area.size.height));
            let bars = (width / STEP).floor().max(1.0);
            let per_bar = seconds * peaks.per_second / f64::from(bars);
            for bar in 0..bars as usize {
                let from = (bar as f64 * per_bar) as usize;
                let to = ((bar + 1) as f64 * per_bar).ceil() as usize;
                let slice = peaks.values.get(from..to.min(peaks.values.len()));
                let loud = slice.and_then(|slice| slice.iter().max()).copied();
                let tall = (f32::from(loud.unwrap_or(0)) / 255.0 * height).max(1.0);
                let left = bar as f32 * STEP;
                let colour = match left < heard * width {
                    true => theme::ACCENT,
                    false => theme::faded(0xffffff, 0.3),
                };
                let at = area.origin + point(px(left), px((height - tall) / 2.0));
                let place = Bounds::new(at, size(px(BAR), px(tall)));
                window.paint_quad(fill(place, colour).corner_radii(px(1.0)));
            }
        },
    )
    .size_full()
}

impl Render for SourcePicture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let transport = self.models.transport.read(cx);
        let Some(source) = transport.source() else {
            return div().into_any_element();
        };
        let (media, part, end) = (source.media.clone(), source.part(), source.end);
        let heard = (transport.source_frame() / end.max(1.0)) as f32;
        let seconds = end / transport.fps();
        let is_sound = media.kind == MediaKind::Audio;
        let (poster, peaks) = self.models.pictures.update(cx, |pictures, cx| {
            let peaks = is_sound.then(|| pictures.peaks(&media.id, cx)).flatten();
            (pictures.poster(&media.id, cx), peaks)
        });
        let sound: Option<AnyElement> = peaks.map(|peaks| {
            div()
                .w_full()
                .h(px(160.0))
                .max_h_full()
                .child(wave(peaks, seconds, heard))
                .into_any_element()
        });
        let name = media.name.clone();
        let carried = MediaDrag {
            media: Arc::clone(&media),
            part,
            picture: poster,
        };
        div()
            .id("source-picture")
            .role(Role::Image)
            .aria_label(format!("Source: {name}"))
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .px(px(40.0))
            .children(sound)
            .on_mouse_down(MouseButton::Left, |_, window, cx| go_home(window, cx))
            .on_click(cx.listener(|this, _, _, cx| {
                this.models
                    .transport
                    .update(cx, |transport, _| transport.toggle_source());
            }))
            .on_drag(carried, |drag, grip, _, cx| {
                cx.new(|_| Carried::media(drag, grip))
            })
            .into_any_element()
    }
}
