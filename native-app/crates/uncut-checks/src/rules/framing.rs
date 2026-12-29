use std::cmp::Reverse;
use std::sync::LazyLock;

use indexmap::IndexMap;
use serde_json::Value;
use uncut_compat::number::{round, to_text};
use uncut_compat::pattern::Regex;
use uncut_core::clip_box::{ClipBox, Rect, Size};
use uncut_model::{
    Canvas, Frame, Item, ItemType, JsonField, Keyframe, Media, MediaKind, Track, TrackKind,
    Transform,
};

use super::Findings;
use crate::check::{Finding, Fix};
use crate::context::{Context, Lane, field, first_of, is_locked, update};
use crate::text::built_in;

/// Canvas pixels within which two clips show the picture the same way.
const SAME_FRAMING: f64 = 2.0;
const CAMERA_CAPTURE: &str = "capture.camera";

static CAMERA_NAME: LazyLock<Regex> = LazyLock::new(|| built_in(r"\b(camera|webcam|facecam)\b"));

struct Shot<'a> {
    item: &'a Item,
    start: Frame,
}

struct Framing<'a> {
    /// Where the whole picture is at the last frame of its first clip.
    picture: Rect,
    shots: Vec<Shot<'a>>,
}

pub(crate) fn camera_framing(context: &Context, findings: &mut Findings) {
    for lane in &context.lanes {
        if lane.track.hidden == Some(true) || lane.track.kind != TrackKind::Video {
            continue;
        }
        for (media, framings) in framings_of(context, lane) {
            if framings.len() > 1 {
                findings.add(mixed_framing(context, lane.track, media, &framings));
            }
        }
    }
}

/// By camera, the framings of its clips in the order they come.
fn framings_of<'a>(
    context: &Context<'a>,
    lane: &Lane<'a>,
) -> impl Iterator<Item = (&'a Media, Vec<Framing<'a>>)> {
    let mut cameras: IndexMap<&str, (&Media, Vec<Framing>)> = IndexMap::new();
    for (_, item, start) in lane.placed() {
        let sound = context.media_of(item);
        let media = sound
            .map(|sound| sound.media)
            .filter(|media| item.item_type == ItemType::Clip && is_camera(media));
        let Some(media) = media else {
            continue;
        };
        let picture = picture_of(item, media, &context.project.canvas);
        let (_, framings) = cameras.entry(&media.id).or_insert((media, Vec::new()));
        let shot = Shot { item, start };
        let same = framings
            .iter_mut()
            .find(|framing| is_same(framing.picture, picture));
        match same {
            Some(framing) => framing.shots.push(shot),
            None => framings.push(Framing {
                picture,
                shots: vec![shot],
            }),
        }
    }
    cameras.into_values()
}

fn is_camera(media: &Media) -> bool {
    let is_capture = media
        .source
        .as_ref()
        .is_some_and(|source| source.module == CAMERA_CAPTURE);
    media.kind == MediaKind::Video
        && (is_capture || CAMERA_NAME.is_match(&media.name.to_ascii_lowercase()))
}

fn picture_of(item: &Item, media: &Media, canvas: &Canvas) -> Rect {
    let transform = item.transform.clone().unwrap_or_else(Transform::new);
    let last = item.duration - 1.0;
    let size = Size::of_media(media);
    ClipBox::at(&transform, item.keys.as_deref(), canvas, size, last).content
}

fn is_same(a: Rect, b: Rect) -> bool {
    let differences = [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h];
    differences
        .iter()
        .all(|difference| difference.abs() <= SAME_FRAMING)
}

/// The framing most clips have counts, on a tie the least zoomed one.
fn mixed_framing(context: &Context, track: &Track, media: &Media, framings: &[Framing]) -> Finding {
    let mut ranked: Vec<_> = framings.iter().collect();
    ranked.sort_by(|a, b| {
        let by_count = Reverse(a.shots.len()).cmp(&Reverse(b.shots.len()));
        by_count.then(a.picture.w.total_cmp(&b.picture.w))
    });
    let base = ranked[0];
    let others = framings
        .iter()
        .filter(|framing| !std::ptr::eq(*framing, base));
    let odd: Vec<_> = others
        .flat_map(|framing| framing.shots.iter().map(|shot| (shot, framing.picture)))
        .collect();
    let clips: usize = framings.iter().map(|framing| framing.shots.len()).sum();
    let differences: Vec<_> = odd
        .iter()
        .map(|(shot, picture)| {
            let at = context.seconds(shot.start);
            let difference = difference(base.picture, *picture);
            format!("{} at {at} ({difference})", shot.item.id)
        })
        .collect();
    let message = format!(
        "{} of {clips} clips of {} are framed differently from the rest: {}.",
        odd.len(),
        media.name,
        differences.join(", ")
    );
    Finding::new(format!("camera-framing:{}:{}", track.id, media.id), message)
        .items(odd.iter().map(|(shot, _)| shot.item.id.clone()).collect())
        .at(first_of(odd.iter().map(|(shot, _)| shot.start)))
        .fix(framing_fix(track, base, odd.iter().map(|(shot, _)| shot.item)))
        .hint("Give every clip of one camera the same framing (change all of them, not only the one asked about), or say why a punch-in is on purpose.")
}

fn difference(base: Rect, picture: Rect) -> String {
    let zoom = picture.w / base.w;
    if (zoom - 1.0).abs() > 0.005 {
        let direction = if zoom > 1.0 { "in" } else { "out" };
        let percent = to_text(round((zoom - 1.0).abs() * 100.0));
        return format!("zoomed {direction} {percent}%");
    }
    let distance = f64::hypot(picture.x - base.x, picture.y - base.y);
    format!("moved {} px", to_text(round(distance)))
}

/// Every odd clip without keys gets the transform of a clip framed the common way.
fn framing_fix<'a>(
    track: &Track,
    base: &Framing,
    odd: impl Iterator<Item = &'a Item>,
) -> Option<Fix> {
    let model = base.shots.iter().find(|shot| !is_keyed(shot.item))?.item;
    let transform = model.transform.as_ref();
    let transform = transform.map_or(Value::Null, JsonField::to_value);
    let ops: Vec<_> = odd
        .filter(|item| !is_keyed(item) && !is_locked(track, item))
        .map(|item| update(item, field("transform", transform.clone())))
        .collect();
    let summary = format!("Frame every clip of the camera like {}", model.id);
    (!ops.is_empty()).then(|| Fix::new(summary, ops))
}

fn is_keyed(item: &Item) -> bool {
    let moves_picture = |key: &Keyframe| {
        let values = [
            key.x,
            key.y,
            key.scale,
            key.opacity,
            key.mask_x,
            key.mask_y,
            key.mask_w,
            key.mask_h,
        ];
        values.iter().any(Option::is_some)
    };
    let keys = item.keys.as_deref().unwrap_or_default();
    keys.iter().any(moves_picture)
}
