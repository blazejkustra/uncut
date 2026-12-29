//! Answers of the TypeScript core, made by judge/ts/core.ts.

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::{Value, json};
use uncut_compat::json as js;
use uncut_core::captions::{CaptionSettings, automatic_line_length};
use uncut_core::clip_box::Size;
use uncut_core::component::natural_size;
use uncut_core::edit::{
    FrameRange, SectionPlan, lock_rest, mark_section, remove_section, slice_project,
};
use uncut_core::effects::{
    BlendMode, ClipEffects, ClipMask, ColourTable, MaskShape, Shake, clip_effects, read_cube,
};
use uncut_core::links::{Links, SoundParts};
use uncut_core::source::reversed_range;
use uncut_core::text::{TextDecor, TextPlacement, character_count, look_of, word_count};
use uncut_core::transcript::{HeardWord, Transcripts, words_in, words_on_main};
use uncut_core::transition::{Reveal, RevealShape, TransitionEffect, incoming, outgoing};
use uncut_core::words::describe_op;
use uncut_maths::{FittedSpring, Spring};
use uncut_model::timeline::resolve_starts;
use uncut_model::{
    Canvas, CaptionLines, CaptionWord, Item, ItemType, JsonField, Keyframe, ModuleUse, Object, Op,
    Project, ProjectLut, SectionState, SpeedKey, Theme, Track, Transform,
};

const TOLERANCE: f64 = 1e-9;
/// A stored table holds 32-bit numbers.
const TABLE_TOLERANCE: f64 = 1e-7;
/// Every how many numbers of a colour table core.ts prints one.
const TABLE_STEP: usize = 1511;

fn answers(function: &str) -> impl Iterator<Item = (Value, Value)> {
    let file = std::env::var_os("UNCUT_NODE_ANSWERS").map_or_else(
        || PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/node.jsonl")),
        PathBuf::from,
    );
    let answers: Vec<_> = std::fs::read_to_string(file)
        .unwrap()
        .lines()
        .map(|line| js::parse(line).unwrap())
        .filter(|line| line["fn"] == *function)
        .map(|line| (line["input"].clone(), line["expect"].clone()))
        .collect();
    assert!(!answers.is_empty(), "no answers of {function}");
    answers.into_iter()
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

fn numbers(value: &Value) -> Vec<f64> {
    value.as_array().unwrap().iter().map(number).collect()
}

fn read<T: JsonField>(value: &Value) -> T {
    T::from_value(value.clone()).unwrap()
}

fn read_some<T: JsonField>(value: &Value) -> Option<T> {
    (!value.is_null()).then(|| read(value))
}

fn canvas(value: &Value) -> Canvas {
    let fps = value["fps"].as_f64().unwrap_or(30.0);
    Canvas::new(number(&value["width"]), number(&value["height"]), fps)
}

fn size(value: &Value) -> Size {
    Size {
        width: number(&value[0]),
        height: number(&value[1]),
    }
}

/// Equal, with numbers as close as the judge asks. Keys of an object may be in any order.
fn is_close(actual: &Value, expected: &Value, tolerance: f64) -> bool {
    match (actual, expected) {
        (Value::Number(_), Value::Number(_)) => {
            let (actual, expected) = (number(actual), number(expected));
            (actual - expected).abs() <= tolerance * expected.abs().max(1.0)
        }
        (Value::Array(actual), Value::Array(expected)) => {
            let mut pairs = actual.iter().zip(expected);
            actual.len() == expected.len() && pairs.all(|(a, b)| is_close(a, b, tolerance))
        }
        (Value::Object(actual), Value::Object(expected)) => {
            actual.len() == expected.len()
                && expected.iter().all(|(key, expected)| {
                    let actual = actual.get(key);
                    actual.is_some_and(|actual| is_close(actual, expected, tolerance))
                })
        }
        _ => actual == expected,
    }
}

#[track_caller]
fn assert_close(actual: &Value, expected: &Value, input: &Value) {
    assert!(
        is_close(actual, expected, TOLERANCE),
        "for {input}\n   got {actual}\nwanted {expected}"
    );
}

/// An object without the fields that are null.
fn without_nulls(value: Value) -> Value {
    let Value::Object(mut fields) = value else {
        return value;
    };
    fields.retain(|_, field| !field.is_null());
    Value::Object(fields)
}

#[test]
fn springs() {
    for (input, expected) in answers("spring") {
        let own = |key: &str| number(&input["spring"][key]);
        let spring = Spring {
            stiffness: own("stiffness"),
            damping: own("damping"),
            mass: own("mass"),
            velocity: own("velocity"),
        };
        let states = numbers(&input["at"]).into_iter().map(|seconds| {
            let state = spring.state_at(seconds);
            json!({ "value": state.value, "velocity": state.velocity })
        });
        let fitted = FittedSpring::new(spring);
        let shares = numbers(&input["shares"]);
        let actual = json!({
            "states": states.collect::<Vec<_>>(),
            "settles": spring.settle_time(),
            "eased": shares.into_iter().map(|share| fitted.at(share)).collect::<Vec<_>>(),
        });
        assert_close(&actual, &expected, &input);
    }
}

#[test]
fn the_named_springs() {
    for (name, expected) in answers("preset") {
        let spring = match name.as_str().unwrap() {
            "spring" | "spring.settle" => Spring::SETTLE,
            "spring.snap" => Spring::SNAP,
            "spring.land" => Spring::LAND,
            "spring.bounce" => Spring::BOUNCE,
            other => panic!("no such spring: {other}"),
        };
        let fitted = FittedSpring::new(spring);
        let shares = [0.0, 0.05, 0.2, 0.33, 0.5, 0.8, 0.97, 1.0];
        assert_close(
            &json!(shares.map(|share| fitted.at(share))),
            &expected,
            &name,
        );
    }
}

#[test]
fn speed_ramps() {
    for (input, expected) in answers("ramp") {
        let mut item = Item::new("ramp".to_owned(), ItemType::Clip, 180.0);
        item.speed = input["item"]["speed"].as_f64();
        item.speed_keys = Some(read::<Vec<SpeedKey>>(&input["item"]["speedKeys"]));
        let at = numbers(&input["at"]);
        let every = |read: &dyn Fn(f64) -> f64| at.iter().map(|at| read(*at)).collect::<Vec<_>>();
        let actual = json!({
            "speeds": every(&|local| item.speed_at(local)),
            "sourceFrames": every(&|local| item.source_frames(local)),
            "localFrames": every(&|frames| item.local_frame(frames)),
        });
        assert_close(&actual, &expected, &input);
    }
}

fn reveal_shape(name: &str) -> RevealShape {
    match name {
        "wipe" => RevealShape::Wipe,
        "wipe-left" => RevealShape::WipeLeft,
        "wipe-up" => RevealShape::WipeUp,
        "wipe-down" => RevealShape::WipeDown,
        "iris" => RevealShape::Iris,
        "circle-close" => RevealShape::CircleClose,
        "split-v" => RevealShape::Split,
        "split-h" => RevealShape::SplitHorizontal,
        "box" => RevealShape::Box,
        "diamond" => RevealShape::Diamond,
        "diagonal" => RevealShape::Diagonal,
        "clock" => RevealShape::Clock,
        "blinds" => RevealShape::Blinds,
        other => panic!("no such shape: {other}"),
    }
}

#[test]
fn the_edges_of_reveals() {
    for (input, expected) in answers("reveal") {
        let reveal = Reveal {
            shape: reveal_shape(input["shape"].as_str().unwrap()),
            share: number(&input["share"]),
        };
        let (width, height) = (number(&input["width"]), number(&input["height"]));
        let points = input["points"].as_array().unwrap().iter();
        let distances = points
            .map(|point| reveal.distance(width, height, number(&point[0]), number(&point[1])))
            .collect::<Vec<_>>();
        assert_close(&json!(distances), &expected, &input);
    }
}

/// The effect the TypeScript core describes.
fn transition_effect(value: &Value) -> TransitionEffect {
    let or = |key: &str, default: f64| value[key].as_f64().unwrap_or(default);
    let plain = |shape| {
        value[shape].as_f64().map(|share| Reveal {
            shape: reveal_shape(shape),
            share,
        })
    };
    let mask = value["mask"].as_object().map(|mask| Reveal {
        shape: reveal_shape(mask["shape"].as_str().unwrap()),
        share: number(&mask["p"]),
    });
    TransitionEffect {
        opacity: or("opacity", 1.0),
        reveal: plain("wipe").or(plain("iris")).or(mask),
        shift_x: or("shift", 0.0),
        shift_y: or("shiftY", 0.0),
        zoom: or("zoom", 1.0),
        blur: or("blur", 0.0),
    }
}

fn assert_effect(actual: TransitionEffect, expected: TransitionEffect, input: &Value) {
    assert_eq!(actual.reveal, expected.reveal, "{input}");
    let parts = |effect: TransitionEffect| {
        let shift = [effect.shift_x, effect.shift_y];
        json!([effect.opacity, shift, effect.zoom, effect.blur])
    };
    assert_close(&parts(actual), &parts(expected), input);
}

#[test]
fn transitions() {
    for (input, expected) in answers("transition") {
        let module = input["module"].as_str().unwrap();
        let share = number(&input["share"]);
        let canvas = canvas(&input["canvas"]);
        let wanted = |side: &str| transition_effect(&expected[side]);
        assert_effect(incoming(module, share, &canvas), wanted("incoming"), &input);
        assert_effect(outgoing(module, share, &canvas), wanted("outgoing"), &input);
    }
}

fn clip_with(effects: &Value, project: &Value) -> (Item, Project) {
    let mut item = Item::new("clip".to_owned(), ItemType::Clip, 100.0);
    item.effects = Some(read::<Vec<ModuleUse>>(effects));
    let canvas = Canvas::new(1920.0, 1080.0, 30.0);
    let mut owner = Project::new(String::new(), String::new(), canvas, Vec::new(), Vec::new());
    owner.luts = read_some::<Vec<Arc<ProjectLut>>>(&project["luts"]);
    (item, owner)
}

fn shape_name(shape: MaskShape) -> &'static str {
    match shape {
        MaskShape::Rectangle => "rectangle",
        MaskShape::Ellipse => "ellipse",
    }
}

fn mask_value(mask: &ClipMask) -> Value {
    json!({
        "shape": shape_name(mask.shape),
        "invert": mask.invert,
        "x": mask.x,
        "y": mask.y,
        "w": mask.w,
        "h": mask.h,
        "radius": mask.radius,
        "feather": mask.feather,
    })
}

fn blend_name(mode: BlendMode) -> Option<&'static str> {
    match mode {
        BlendMode::Normal => None,
        BlendMode::Screen => Some("screen"),
        BlendMode::Multiply => Some("multiply"),
        BlendMode::Overlay => Some("overlay"),
        BlendMode::Add => Some("add"),
        BlendMode::Lighten => Some("lighten"),
        BlendMode::Darken => Some("darken"),
    }
}

fn hex(colour: [f32; 3]) -> String {
    let digits = colour.map(|channel| format!("{:02x}", (channel * 255.0).round() as u8));
    format!("#{}", digits.concat())
}

/// The effects as the TypeScript core lists them, without their colours.
fn effects_value(effects: &ClipEffects) -> Value {
    without_nulls(json!({
        "posterize": effects.posterize,
        "mirror": effects.mirror.then_some(true),
        "shake": effects.shake.map(|shake| json!({ "amount": shake.amount, "speed": shake.speed })),
        "pixelate": effects.pixelate,
        "rgbSplit": effects.rgb_split,
        "sharpen": effects.sharpen,
        "glow": effects.glow.map(|glow| json!({
            "amount": glow.amount,
            "threshold": glow.threshold,
            "radius": glow.radius,
        })),
        "blur": effects.blur,
        "pulse": effects.pulse.map(|pulse| json!({ "amount": pulse.amount, "period": pulse.period })),
        "vignette": effects.vignette.map(|it| json!({ "amount": it.amount, "size": it.size })),
        "grain": effects.grain.map(|amount| json!({ "amount": amount })),
        "letterbox": effects.letterbox.map(|ratio| json!({ "ratio": ratio })),
        "key": effects.key.map(|key| json!({
            "color": hex(key.colour),
            "tolerance": key.tolerance,
            "softness": key.softness,
            "spill": key.spill,
        })),
        "mask": effects.mask.as_ref().map(mask_value),
        "blend": blend_name(effects.blend),
        "cutout": effects.cutout.map(|cutout| json!({
            "mode": if cutout.person { "person" } else { "subject" },
            "softness": cutout.softness,
            "shrink": cutout.shrink,
        })),
        "faceBlur": effects.face_blur.as_ref().map(|blur| without_nulls(json!({
            "amount": blur.amount,
            "shape": shape_name(blur.shape),
            "feather": blur.feather,
            "padding": blur.padding,
            "faces": (!blur.faces.is_empty()).then_some(&blur.faces),
        }))),
    }))
}

fn sampled(table: &ColourTable) -> Value {
    let numbers: Vec<_> = table.rgb.iter().flatten().copied().map(f64::from).collect();
    let samples = numbers.len() / TABLE_STEP;
    json!(
        (0..samples)
            .map(|sample| numbers[sample * TABLE_STEP])
            .collect::<Vec<_>>()
    )
}

#[test]
fn the_effects_of_a_clip() {
    for (input, mut expected) in answers("effects") {
        let (item, project) = clip_with(&input["effects"], &input["project"]);
        let Some(effects) = clip_effects(&item, &project) else {
            assert_eq!(expected, Value::Null, "{input}");
            continue;
        };
        let expected = expected.as_object_mut().unwrap_or_else(|| {
            panic!("nothing is drawn for {input}, but {effects:?}");
        });
        let colour = expected.shift_remove("colour").unwrap_or_default();
        let table = effects.colour.as_deref();
        let actual = table.map_or(Value::Null, sampled);
        assert!(is_close(&actual, &colour, TABLE_TOLERANCE), "{input}");
        assert_close(&effects_value(&effects), &json!(expected), &input);
    }
}

#[test]
fn a_colour_between_the_points_of_a_table() {
    for (input, expected) in answers("lutAt") {
        let (item, project) = clip_with(&input["effects"], &Value::Null);
        let table = clip_effects(&item, &project).unwrap().colour.unwrap();
        let colour = json!(table.at([0.31, 0.62, 1.0]));
        assert!(is_close(&colour, &expected, TABLE_TOLERANCE), "{colour}");
    }
}

#[test]
fn shaken_pictures() {
    for (input, expected) in answers("shake") {
        let shake = Shake {
            amount: number(&input["shake"]["amount"]),
            speed: number(&input["shake"]["speed"]),
        };
        let (shown, zoomed) = (size(&input["size"]), size(&input["zoomed"]));
        let scale = number(&input["scale"]);
        let at = numbers(&input["at"]);
        let offsets = at.iter().map(|seconds| {
            let (dx, dy) = shake.offset_at(*seconds);
            json!({ "dx": dx, "dy": dy })
        });
        let windows = at.iter().map(|seconds| {
            let (x, y) = shake.window_at(*seconds, shown, zoomed, scale);
            json!({ "x": x, "y": y })
        });
        let actual = json!({
            "zoom": shake.zoom(shown),
            "offsets": offsets.collect::<Vec<_>>(),
            "windows": windows.collect::<Vec<_>>(),
        });
        assert_close(&actual, &expected, &input);
    }
}

#[test]
fn masks_with_keys() {
    for (input, expected) in answers("mask") {
        let effects = json!([{ "module": "effect.mask", "params": input["params"] }]);
        let (item, project) = clip_with(&effects, &Value::Null);
        let mask = clip_effects(&item, &project).unwrap().mask.unwrap();
        let keys: Vec<Keyframe> = read(&input["keys"]);
        let area = Size {
            width: number(&input["box"]["w"]),
            height: number(&input["box"]["h"]),
        };
        let at = numbers(&input["at"]).into_iter();
        let masks = at.map(|frame| mask_value(&mask.at(Some(&keys), frame, area, 30.0)));
        assert_close(&json!(masks.collect::<Vec<_>>()), &expected, &input);
    }
}

fn decor_value(decor: &TextDecor) -> Value {
    without_nulls(json!({
        "stroke": decor.stroke.as_ref().map(|stroke| without_nulls(json!({
            "width": stroke.width,
            "color": stroke.color,
        }))),
        "shadow": decor.shadow.as_ref().map(|shadow| without_nulls(json!({
            "x": shadow.x,
            "y": shadow.y,
            "blur": shadow.blur,
            "color": shadow.color,
            "opacity": shadow.opacity,
        }))),
        "legacyShadow": decor.legacy_shadow,
        "background": decor.background.as_ref().map(|background| without_nulls(json!({
            "color": background.color,
            "opacity": background.opacity,
            "padding": background.padding,
            "radius": background.radius,
            "wrap": background.around_lines.then_some("lines"),
        }))),
    }))
}

/// "box" is what a background without a wrap has.
fn without_the_default_wrap(mut expected: Value) -> Value {
    if let Some(background) = expected["decor"].get_mut("background")
        && background["wrap"] == "box"
    {
        background.as_object_mut().unwrap().remove("wrap");
    }
    expected
}

#[test]
fn texts_and_the_lines_of_captions() {
    for (input, expected) in answers("text") {
        let canvas = canvas(&input["canvas"]);
        let theme: Option<Theme> = read_some(&input["theme"]);
        let style: Object = read(&input["style"]);
        let transform: Transform = read(&input["transform"]);
        let place = TextPlacement::new(Some(&transform), Some(&style), &canvas, theme.as_ref());
        let look = look_of(Some(&style));
        let decor = TextDecor::new(Some(&style), look, place.size);
        let mut captions = Item::new("captions".to_owned(), ItemType::Captions, 100.0);
        captions.style = Some(style);
        captions.transform = Some(transform);
        captions.lines = Some(read::<CaptionLines>(&input["lines"]));
        let settings = CaptionSettings::new(&captions, &canvas, theme.as_ref());
        let actual = json!({
            "place": { "x": place.x, "y": place.y, "w": place.w, "size": place.size },
            "decor": decor_value(&decor),
            "lineLength": automatic_line_length(&captions, &canvas, theme.as_ref()),
            "settings": {
                "maxChars": settings.line_length,
                "maxLines": settings.lines,
                "maxSeconds": settings.seconds,
                "pause": settings.pause,
                "maxWords": settings.words,
            },
        });
        assert_close(&actual, &without_the_default_wrap(expected), &input);
    }
}

#[test]
fn the_letters_and_words_of_markup() {
    for (text, expected) in answers("markup") {
        let shown = text.as_str().unwrap();
        let actual = json!({ "characters": character_count(shown), "words": word_count(shown) });
        assert_eq!(actual, expected, "{text}");
    }
}

#[test]
fn the_natural_sizes_of_components() {
    for (input, expected) in answers("component") {
        let component = input["component"].as_str().unwrap();
        let props: Object = read(&input["props"]);
        let size = natural_size(component, Some(&props), &canvas(&input["canvas"])).unwrap();
        let actual = json!({ "width": size.width, "height": size.height });
        assert_close(&actual, &expected, &input);
    }
}

fn heard_value(heard: &[HeardWord]) -> Value {
    let words = heard.iter().map(|word| {
        without_nulls(json!({
            "clip": word.clip,
            "media": word.media,
            "index": word.index,
            "start": word.from,
            "end": word.to,
            "via": word.via,
        }))
    });
    words.collect()
}

#[test]
fn the_words_and_sounds_of_takes() {
    for (input, expected) in answers("words") {
        let project: Project = read(&input["project"]);
        let transcripts: Vec<(&String, Vec<CaptionWord>)> = input["transcripts"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(media, words)| (media, read(words)))
            .collect();
        let transcripts: Transcripts = transcripts
            .iter()
            .map(|(media, words)| (media.as_str(), words.as_slice()))
            .collect();
        let scope = input["scope"].as_array().unwrap().iter();
        let scope = scope.map(|id| id.as_str().unwrap()).collect();

        let sounds = SoundParts::new(&project.tracks);
        let (mut parts, mut copies) = (Object::new(), Object::new());
        for track in &project.tracks {
            for (index, item) in track.items.iter().enumerate() {
                let ids: Vec<_> = sounds.of(item).iter().map(|part| &part.id).collect();
                parts.insert(item.id.clone(), json!(ids));
                let copy = reversed_range(&project, track, index);
                let copy = copy.map(|copy| json!({ "from": copy.from, "to": copy.to }));
                copies.insert(item.id.clone(), json!(copy));
            }
        }
        let actual = json!({
            "parts": parts,
            "copies": copies,
            "onMain": heard_value(&words_on_main(&project, &transcripts)),
            "scoped": heard_value(&words_in(&project, &transcripts, &scope)),
        });
        for part in ["parts", "copies", "onMain", "scoped"] {
            assert_close(&actual[part], &expected[part], &input["project"]);
        }
    }
}

#[test]
fn parts_of_a_timeline() {
    for (input, expected) in answers("slice") {
        let project: Project = read(&input["project"]);
        for (range, expected) in input["ranges"]
            .as_array()
            .unwrap()
            .iter()
            .zip(expected.as_array().unwrap())
        {
            let wanted = FrameRange {
                from: number(&range["from"]),
                to: number(&range["to"]),
            };
            let within = wanted.within(&project);
            let within = within.map(|range| json!({ "from": range.from, "to": range.to }));
            assert_close(&json!(within), &expected["within"], range);
            let part = match slice_project(&project, wanted) {
                Ok(part) => part.to_value(),
                Err(problem) => json!({ "problem": problem }),
            };
            assert_close(&part, &expected["part"], &input["project"]);
        }
    }
}

#[test]
fn words_of_ops() {
    for (input, expected) in answers("describe") {
        let project: Project = read(&input["project"]);
        let told = input["told"].as_array().unwrap();
        for (told, expected) in told.iter().zip(expected.as_array().unwrap()) {
            let op = read::<Op>(&told["op"]);
            let words = describe_op(&op, &project, told["hint"].as_str());
            assert_eq!(words, expected.as_str().unwrap(), "{told}");
        }
    }
}

#[test]
fn drifts_of_linked_items() {
    for (input, expected) in answers("drift") {
        let tracks: Vec<Arc<Track>> = read(&input["tracks"]);
        let links = Links::new(&tracks);
        let starts = resolve_starts(&tracks);
        let items = input["items"].as_array().unwrap().iter();
        let drifts = items.map(|id| links.drift(id.as_str().unwrap(), &starts));
        assert_close(&json!(drifts.collect::<Vec<_>>()), &expected, &input);
    }
}

fn plan_value(plan: Result<SectionPlan, &'static str>) -> Value {
    match plan {
        Ok(plan) => json!({ "ops": plan.ops.to_value(), "summary": plan.summary }),
        Err(problem) => json!({ "problem": problem }),
    }
}

#[test]
fn plans_that_mark_sections() {
    for (input, expected) in answers("sections") {
        let project: Project = read(&input["project"]);
        let mark = &input["mark"];
        let state = SectionState::parse(mark["state"].as_str().unwrap()).unwrap();
        let frames = (number(&mark["from"]), number(&mark["to"]));
        let note = mark["note"].as_str().unwrap_or_default();
        let marked = mark_section(&project, frames, state, note);
        let id = marked.as_ref().ok().map(|(id, _)| id.clone());
        let mut marked = plan_value(marked.map(|(_, plan)| plan));
        if let Some(id) = id {
            marked["id"] = json!(id);
        }
        let removed = remove_section(&project, input["remove"].as_str().unwrap());
        let actual = json!({
            "mark": marked,
            "remove": plan_value(removed),
            "rest": plan_value(lock_rest(&project)),
        });
        assert_close(&actual, &expected, &input);
    }
}

#[test]
fn cube_files() {
    for (input, expected) in answers("cube") {
        let text = input["text"].as_str().unwrap();
        let actual = match read_cube(text, input["name"].as_str().unwrap()) {
            Ok(table) => json!({
                "id": table.id,
                "name": table.name,
                "size": table.size,
                "start": &table.data[..64],
            }),
            Err(problem) => json!({ "problem": problem.to_string() }),
        };
        assert_close(&actual, &expected, &input);
    }
}
