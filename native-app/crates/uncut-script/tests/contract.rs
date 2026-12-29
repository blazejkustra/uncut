//! What the documentation promises.

mod common;

use common::{Desk, whole};
use uncut_scene::{
    Blend, Cap, Color, Fill, FontName, NodeContent, Outline, PictureRef, TextAlign, TextWidth,
};
use uncut_script::check;

const WHITE: Color = Color([1.0; 4]);

#[test]
fn common_fields_are_read_with_their_defaults() {
    let desk = Desk::new();
    let plain = desk.node("return rect({ w: 100, h: 50 })");
    assert_eq!(
        (plain.x, plain.y, plain.w, plain.h),
        (0.0, 0.0, Some(100.0), Some(50.0))
    );
    assert_eq!(
        (plain.anchor, plain.scale, plain.opacity),
        ([0.0; 2], [1.0; 2], 1.0)
    );
    let NodeContent::Shape(shape) = plain.content else {
        panic!("a shape");
    };
    assert_eq!(shape.fill, Some(Fill::Solid(WHITE)), "white without a fill");

    let node = desk.node(
        "return ellipse({ w: 9, h: 9, x: 1, y: 2, anchor: 'center', scale: 2, rotate: 30, skewX: 5,
            rotateY: 20, opacity: 3, blur: 4, backdropBlur: 6, blend: 'soft-light',
            shadow: { y: 12, color: '#00000066' }, glow: { blur: 10, color: '#ff0000' } })",
    );
    assert_eq!(
        (node.anchor, node.scale, node.rotate),
        ([0.5; 2], [2.0; 2], 30.0)
    );
    assert_eq!((node.skew_x, node.opacity, node.blur), (5.0, 1.0, 4.0));
    let tilt = node.tilt.expect("a tilt");
    assert_eq!((tilt.x, tilt.y, tilt.perspective), (0.0, 20.0, 1200.0));
    assert_eq!((node.backdrop_blur, node.blend), (6.0, Blend::SoftLight));
    let (shadow, glow) = (node.shadow.expect("a shadow"), node.glow.expect("a glow"));
    assert_eq!((shadow.x, shadow.y, shadow.blur), (0.0, 12.0, 24.0));
    assert_eq!((glow.blur, glow.strength), (10.0, 1.0));
}

#[test]
fn wrong_fields_are_named_with_their_place() {
    let desk = Desk::new();
    for (body, expected) in [
        (
            "text({ text: 'Hi', colour: '#fff' })",
            "text(\"Hi\").colour: unknown field, did you mean color?",
        ),
        (
            "rect({ w: 1, h: 1, color: '#fff' })",
            "rect.color: unknown field, did you mean fill?",
        ),
        (
            "rect({ id: 'bar', w: NaN, h: 1 })",
            "rect(\"bar\").w: must be a finite number, got NaN",
        ),
        (
            "rect({ w: '10', h: 1 })",
            "rect.w: must be a number, got \"10\"",
        ),
        ("rect({ w: 10 })", "rect: needs w and h"),
        (
            "rect({ w: 1, h: 1, fill: 'red' })",
            "rect.fill: \"red\" isn't a colour",
        ),
        (
            "rect({ w: 1, h: 1, fill: { linear: 90, stops: ['#fff', [0.5, 'x']] } })",
            "rect.fill.stops[1][1]: \"x\" isn't a colour",
        ),
        (
            "rect({ w: 1, h: 1, fill: { linear: 90 } })",
            "rect.fill.stops: is missing, such as",
        ),
        (
            "group([group({ id: 'card' }, [rect({ w: 1, h: 1, shadow: { spread: 1 } })])])",
            "group > group(\"card\") > rect.shadow.spread: unknown field. It takes x, y, blur, color",
        ),
        (
            "text({ text: 'Hi', lineHeight: 60 })",
            "text(\"Hi\").lineHeight: is a multiple of the size, such as 1.1, got 60",
        ),
        (
            "text({ text: 'Hi', words: (i) => ({ y: 'x' }) })",
            "text(\"Hi\").words[0].y: must be a number",
        ),
        (
            "text({ text: 'Hi', words: 5 })",
            "text.words must be a function",
        ),
        ("text('Hi')", "text takes one object"),
        (
            "rect({ w: 1, h: 1, blend: 'burn' })",
            "rect.blend: \"burn\" is unknown: use normal, multiply",
        ),
        (
            "rect({ w: 1, h: 1 }, [rect({ w: 1, h: 1 })])",
            "rect: can't hold children: put them in a group",
        ),
        ("group({ clip: true }, [])", "group.clip: needs w and h"),
        (
            "footage({ media: 'm-9' })",
            "footage.media: \"m-9\" isn't in the project. It has m-1",
        ),
        (
            "image({ src: 'gone.png' })",
            "image.src: gone.png isn't in graphics/. It takes a file there or a media id",
        ),
        (
            "image({ src: 'brand:face' })",
            "image.src: \"brand:face\" is unknown: use brand:logo",
        ),
        (
            "spring(t, 'spring.wobble')",
            "unknown spring \"spring.wobble\"",
        ),
        ("progress(t, 0, 1, 'fast')", "unknown ease \"fast\""),
        (
            "undefinedThing.x",
            "undefinedThing is not defined (title.js line 4)",
        ),
        (
            "({ kind: 'rect' })",
            "expected a node, such as rect({ w: 100, h: 100 }), got an object",
        ),
        ("mix('#fff', 'blue', 0.5)", "mix: \"blue\" isn't a colour"),
    ] {
        let message = desk.refusal(&format!("return {body}"));
        assert!(message.starts_with("title.js at t = 0: "), "{message}");
        assert!(message.contains(expected), "{body}: {message}");
    }
}

#[test]
fn a_script_without_render_says_so() {
    let desk = Desk::new();
    let message = |source: &str| match desk.load(source) {
        Ok(_) => panic!("{source}"),
        Err(error) => error.to_string(),
    };
    assert!(message("export const x = 1;").contains("export default function render(t"));
    let syntax = message("export default function render(t) {\n  return [;\n}");
    assert!(syntax.contains("title.js line 2"), "{syntax}");
    let missing = message("import { rectangle } from \"uncut\"; export default () => [];");
    assert!(missing.contains("rectangle"), "{missing}");
}

#[test]
fn a_node_is_there_from_at_until_out() {
    let desk = Desk::new();
    let source = whole(
        "return [rect({ id: 'a', name: 'First', at: 1, out: 2, w: 1, h: 1 }),
            row([rect({ id: 'b', at: 1, w: 5, h: 5 })])]",
    );
    let script = desk.load(&source).expect("a script");
    let at = |seconds| script.evaluate(seconds).expect("nodes");
    let ids = |seconds| {
        at(seconds)
            .nodes
            .iter()
            .filter(|node| node.id.is_some())
            .count()
    };
    assert_eq!([0.0, 1.0, 1.99, 2.0].map(ids), [0, 1, 1, 0]);
    let elements = at(0.0).elements;
    assert_eq!(elements.len(), 2);
    let first = &elements[0];
    assert_eq!((first.name.as_deref(), first.kind), (Some("First"), "rect"));
    assert_eq!((first.at, first.out), (Some(1.0), Some(2.0)));
    let NodeContent::Flex(flex) = &at(0.0).nodes[0].content else {
        panic!("a row");
    };
    assert!(flex.children[0].is_hidden, "it keeps its place in the row");
}

#[test]
fn info_and_props_reach_the_script() {
    let desk = Desk::new();
    let source = "import { text } from 'uncut';
        export const props = { title: 'Hello', list: [3, 1, 2] };
        export default (t, { width, height, fps, frame, duration, props, canvas }) =>
            text({ text: [width, height, fps, frame, duration, props.title, props.size, canvas.width].join(' ') });";
    desk.write("title.js", source);
    let mut graphic = desk.graphic();
    graphic.props = r#"{ "title": "Mine", "size": 7 }"#.to_owned();
    let script = uncut_script::Script::load(
        graphic,
        desk.around(),
        desk.resolver.clone(),
        uncut_script::Patience::Preview,
    );
    let drawn = script.expect("a script").evaluate(0.5).expect("nodes");
    let NodeContent::Text(text) = &drawn.nodes[0].content else {
        panic!("a text");
    };
    assert_eq!(&*text.text, "1920 1080 30 15 4 Mine 7 1920");
}

#[test]
fn text_takes_coloured_runs() {
    let desk = Desk::new();
    let node = desk.node(
        "return text({ text: ['One ', { text: 'two', color: '#ff0000', weight: 700, italic: true, font: 'Inter' }, ' three'],
            size: 60, w: 500, align: 'center', maxLines: 2, words: (i) => ({ y: 10 * i }) })",
    );
    let NodeContent::Text(text) = node.content else {
        panic!("a text");
    };
    assert_eq!(&*text.text, "One two three");
    let span = &text.spans[0];
    assert_eq!(
        (span.range.clone(), span.weight, span.italic),
        (4..7, Some(700.0), Some(true))
    );
    assert_eq!(
        span.fonts.as_ref().map(|fonts| fonts[0].clone()),
        Some(FontName::named("Inter"))
    );
    let shifts: Vec<f64> = text.parts.iter().map(|part| part.shift[1]).collect();
    assert_eq!(shifts, [0.0, 10.0, 20.0]);
    assert_eq!(text.parts[2].range, 8..13);
    let style = &text.style;
    assert_eq!(
        (style.align, style.width, style.max_lines),
        (TextAlign::Center, TextWidth::Fixed(500.0), Some(2))
    );
}

#[test]
fn polish_letters_of_a_graphic_are_of_its_font() {
    let desk = Desk::new();
    let node = desk.node("return text({ text: 'aZażółć gęślą jaźń', font: 'DM Sans', size: 60 })");
    let NodeContent::Text(text) = node.content else {
        panic!("a text");
    };
    let laid = desk.resolver.borrow_mut().lay_out(&text);
    let of_font = laid.runs[0].font.data.as_ref();
    assert!(
        laid.runs
            .iter()
            .all(|run| run.font.data.as_ref() == of_font)
    );
}

#[test]
fn strokes_end_round_unless_told() {
    let desk = Desk::new();
    for (stroke, cap) in [
        ("{ width: 4 }", Cap::Round),
        ("{ width: 4, cap: 'butt' }", Cap::Butt),
        ("{ width: 4, cap: 'square' }", Cap::Square),
        ("'#fff'", Cap::Round),
    ] {
        let node = desk.node(&format!(
            "return path({{ d: 'M0 0H9', stroke: {stroke}, dash: [4, 8] }})"
        ));
        let NodeContent::Shape(shape) = node.content else {
            panic!("a shape");
        };
        let line = shape.stroke.expect("a stroke");
        assert_eq!((line.cap, line.dash), (cap, vec![4.0, 8.0]));
        assert!(shape.fill.is_none());
    }
}

#[test]
fn an_arc_lies_about_its_centre() {
    let desk = Desk::new();
    let node = desk.node("return arc({ r: 100, inner: 60, to: 90, radius: 8, fill: '#fff' })");
    assert_eq!(
        (node.w, node.h, node.anchor),
        (Some(200.0), Some(200.0), [0.5; 2])
    );
    let NodeContent::Shape(shape) = node.content else {
        panic!("a shape");
    };
    let Outline::Sector(sector) = shape.outline else {
        panic!("a sector");
    };
    assert_eq!(
        (sector.inner, sector.from, sector.to, sector.radius),
        (Some(60.0), 0.0, 90.0, 8.0)
    );
}

#[test]
fn pictures_come_from_the_project() {
    let desk = Desk::new();
    desk.write("photo.png", "x");
    let source = |body: &str| match desk.node(body).content {
        NodeContent::Image { picture, .. } => picture,
        other => panic!("{other:?}"),
    };
    let media = |seconds| PictureRef::Media {
        id: "m-1".to_owned(),
        seconds,
    };
    assert_eq!(
        source("return image({ src: 'photo.png' })"),
        PictureRef::File("photo.png".to_owned())
    );
    assert_eq!(
        source("return image({ src: 'brand:logo' })"),
        PictureRef::File("brand:logo".to_owned())
    );
    assert_eq!(source("return image({ src: 'm-1' })"), media(0.0));
    assert_eq!(
        source("return footage({ media: 'm-1', time: 2.5 })"),
        media(2.5)
    );
}

#[test]
fn an_svg_keeps_its_shape() {
    let desk = Desk::new();
    desk.write("logo.svg", "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='20'><rect width='40' height='20'/></svg>");
    let inner = |body: &str| {
        let node = desk.node(body);
        let NodeContent::Group { children, .. } = node.content else {
            panic!("a group");
        };
        (node.w, node.h, children[0].y, children[0].h)
    };
    assert_eq!(
        inner("return svg({ src: 'logo.svg', w: 100 })"),
        (Some(100.0), Some(50.0), 0.0, Some(50.0))
    );
    assert_eq!(
        inner("return svg({ src: 'logo.svg', w: 100, h: 100 })"),
        (Some(100.0), Some(100.0), 25.0, Some(50.0))
    );
    assert!(
        desk.draw("return svg({ src: 'logo.svg', w: 100, tint: '#f00' })", 0.0)
            .is_ok()
    );
}

#[test]
fn measure_knows_where_letters_stand() {
    let desk = Desk::new();
    let node = desk.node(
        "const m = measure('Hamburg', { size: 100 });
         return text({ text: [m.w > 300, m.h, m.lines, m.baseline, m.xHeight, m.capHeight].map(String).join(' ') })",
    );
    let NodeContent::Text(text) = node.content else {
        panic!("a text");
    };
    let parts: Vec<f64> = text
        .text
        .split(' ')
        .skip(1)
        .map(|part| part.parse().expect("a number"))
        .collect();
    let [height, lines, baseline, small, capital] = parts[..] else {
        panic!("{}", text.text);
    };
    assert!(text.text.starts_with("true"));
    assert_eq!((height, lines), (120.0, 1.0));
    assert!(
        (baseline - 94.0).abs() < 1.0 && (capital - 70.0).abs() < 1.0,
        "{}",
        text.text
    );
    assert!((small - 50.0).abs() < 4.0, "{}", text.text);
}

#[test]
fn points_fill_the_letters() {
    let desk = Desk::new();
    let node = desk.node("return particles({ points: textPoints('II', { size: 200, weight: 700, count: 2000 }), size: 3 })");
    let NodeContent::Particles(particles) = node.content else {
        panic!("particles");
    };
    assert_eq!(particles.points.len(), 2000);
    let left = particles
        .points
        .iter()
        .filter(|point| point[0] < 0.0)
        .count();
    assert!(left.abs_diff(1000) < 20, "{left} lie in the left letter");
    let top = particles
        .points
        .iter()
        .map(|point| point[1])
        .fold(f64::MAX, f64::min);
    let bottom = particles
        .points
        .iter()
        .map(|point| point[1])
        .fold(f64::MIN, f64::max);
    assert!(
        (bottom - top - 140.0).abs() < 6.0,
        "as high as a capital, {}",
        bottom - top
    );
    assert!(
        desk.refusal("return textPoints('x', { count: 6000 })")
            .contains("at most 5000")
    );
}

#[test]
fn helpers_give_the_documented_numbers() {
    let desk = Desk::new();
    let source = whole(
        "const near = (own, wanted, room = 0.006) => {
            if (!(Math.abs(own - wanted) <= room)) throw new Error(`${own} instead of ${wanted}`);
         };
         const top = (preset) => Math.max(...Array.from({ length: 400 }, (_, i) => spring(i / 200, preset)));
         near(top('spring.snap'), 1); near(top('settle'), 1.02); near(top('land'), 1.11); near(top('bounce'), 1.43);
         near(spring(-1), 0); near(spring(3), 1);
         near(progress(1, 0.5, 1), 0.5); near(progress(9, 0, 1), 1); near(progress(1, 1, 0), 1);
         near(keys(0.5, [{ at: 0, value: 0 }, { at: 1, value: 5 }]), 2.5);
         near(keys(0.25, [{ at: 0, x: 0 }, { at: 1, x: 4 }], ease.linear).x, 1);
         near(keys(9, [{ at: 0, value: 0 }, { at: 1, value: 5 }]), 5);
         near(springs(9, [{ at: 0, value: 1 }, { at: 1, value: 5 }, { at: 2, value: 3 }]), 3);
         near(mix([0, 10], [10, 20], 0.5)[1], 15);
         near(ease.back(0.6), 1.1, 0.02); near(ease.glide(0.5), 0.6875);
         const rnd = random(3); const again = random(3);
         near(rnd(), again()); near(rnd.range(5, 5), 5); near(rnd.int(2, 2), 2);
         near(noise(1.5, 2, 3), noise(1.5, 2, 3)); near(Math.abs(noise(0.3)) <= 1, 1);
         near(camera.at(2, [{ at: 0, x: 0, y: 0, zoom: 1 }, { at: 1, x: 100, zoom: 4, length: 1 }]).zoom, 4);
         near(camera.frame({ x: 0, y: 0, w: 100, h: 100 }, { width: 200, height: 200 }).zoom, 2);
         near(camera.look({ x: 10, y: 10, zoom: 2 }, 100, 100).x, 30);
         near(cursorPath(2, [{ x: 0, y: 0 }, { x: 50, y: 60, click: 1.5 }]).x, 50);
         near(cursorPath(1.57, [{ x: 0, y: 0 }, { x: 50, y: 60, click: 1.5 }]).press, 1);
         if (typewriter('hello', 0.1, 20) !== 'he') throw new Error('typewriter');
         if (formatNumber(-12500.456, 2) !== '-12,500.46') throw new Error(formatNumber(-12500.456, 2));
         if (countUp(1200, 9) !== '1,200') throw new Error(countUp(1200, 9));
         return []",
    );
    let script = desk.load(&source).expect("a script");
    script.evaluate(0.0).expect("every number as documented");
}

#[test]
fn a_script_that_remembers_is_found_out() {
    let desk = Desk::new();
    let impure = "import { group, text } from 'uncut'; let count = 0;
        export default () => group({ id: 'card' }, [text({ id: 'n', text: String(count++) })]);";
    desk.write("title.js", impure);
    let error = check(&desk.graphic(), &desk.around(), &desk.resolver).expect_err("a refusal");
    assert!(
        error
            .to_string()
            .contains("\"card\" > \"n\" depends on what was drawn before"),
        "{error}"
    );
    let pure =
        "import { rect } from 'uncut'; export default (t) => rect({ w: 1, h: 1, x: Math.sin(t) });";
    desk.write("title.js", pure);
    let drawn = check(&desk.graphic(), &desk.around(), &desk.resolver).expect("a pure script");
    assert_eq!((drawn.len(), drawn[11].0), (12, 119.0 / 30.0));
    let greedy = "import { rect } from 'uncut'; export const props = { list: [1] };
        export default (t, { props }) => { props.list.push(1); return rect({ w: props.list.length, h: 1 }); };";
    desk.write("title.js", greedy);
    assert!(
        check(&desk.graphic(), &desk.around(), &desk.resolver).is_err(),
        "props are frozen"
    );
}

#[test]
fn the_same_nodes_give_the_same_list() {
    let desk = Desk::new();
    let source =
        "import { rect } from 'uncut'; export default (t) => rect({ w: t < 1 ? 5 : 6, h: 5 });";
    let mut script = desk.load(source).expect("a script");
    let lists = [0.0, 0.5, 1.0, 0.5].map(|seconds| script.draw(seconds).expect("a list"));
    assert!(
        std::sync::Arc::ptr_eq(&lists[0], &lists[1]),
        "nothing moved"
    );
    assert!(std::sync::Arc::ptr_eq(&lists[1], &lists[3]), "kept");
    assert_ne!(lists[1].digest, lists[2].digest);
}

#[test]
fn what_is_too_much_is_refused_with_its_place() {
    let desk = Desk::new();
    for (body, expected) in [
        ("rect({ id: 'far', w: 1, h: 1, x: 200000 })", "far"),
        ("text({ text: 'x'.repeat(10001) })", "10000"),
        ("text({ text: 'x', size: 5000 })", "4000"),
        ("rect({ w: 9, h: 9, blur: 300 })", "200"),
        (
            "Array.from({ length: 33 }, () => group({ blur: 5 }, [ellipse({ w: 9, h: 9 })]))",
            "32",
        ),
        (
            "Array.from({ length: 65 }, () => image({ src: 'm-1', blend: 'multiply' }))",
            "64",
        ),
        ("path({ d: 'M0 0' + 'L1 1'.repeat(10001) })", "10000"),
        ("path({ d: 'M0 0 nonsense' })", "path"),
        ("confetti({ time: 1, count: 6000 })", "5000"),
        (
            "rect({ w: 9, h: 9, fill: { linear: 0, stops: Array(33).fill('#fff') } })",
            "32",
        ),
        (
            "path({ d: 'M0 0H9', dash: Array(17).fill(1), stroke: '#fff' })",
            "16",
        ),
        (
            "path({ d: 'M0 0H90000', dash: [0.001], stroke: '#fff' })",
            "too short",
        ),
        ("svg({ src: 'none.svg' })", "none.svg isn't in graphics/"),
    ] {
        let source = whole(&format!("return {body}"));
        let refused = desk.load(&source).expect("a script").draw(0.0);
        let message = match refused {
            Ok(_) => panic!("{body} was drawn"),
            Err(error) => error.to_string(),
        };
        assert!(message.contains(expected), "{body}: {message}");
    }
}
