//! Where nodes go, and what is refused.

use std::sync::Arc;

use uncut_scene::kurbo::Rect;
use uncut_scene::{
    Blend, Color, Command, DrawList, Fill, Flex, FontName, Fonts, Glow, Node, NodeContent, Outline,
    Particles, Place, Resolver, Shadow, Shape, Stroke, TextAlign, TextNode, TextStyle, TextWidth,
    Tilt, bounds_of,
};

const CANVAS: (u32, u32) = (1920, 1080);
const WHITE: Fill = Fill::Solid(Color([1.0; 4]));

fn resolver() -> Resolver {
    Resolver::new(Fonts::load(&[]))
}

fn drawn(nodes: &[Node]) -> Arc<DrawList> {
    resolver().resolve(nodes, CANVAS).expect("can be drawn")
}

fn refusal(node: Node) -> String {
    let refused = resolver().resolve(&[node], CANVAS);
    refused.expect_err("is refused").to_string()
}

fn block(w: f64, h: f64) -> Node {
    Node::rect(WHITE).sized(w, h)
}

fn boxes(list: &DrawList) -> Vec<Rect> {
    list.commands.iter().filter_map(Command::bounds).collect()
}

fn text(content: &str, align: TextAlign) -> Node {
    Node::new(NodeContent::Text(Box::new(TextNode {
        text: content.into(),
        style: TextStyle {
            fonts: Arc::new([FontName::named("DM Sans")]),
            size: 40.0,
            weight: 400.0,
            italic: false,
            line_height: 1.2,
            letter_spacing: 0.0,
            tabular: false,
            align,
            width: TextWidth::UpTo(4000.0),
            max_lines: None,
        },
        spans: Arc::new([]),
        fill: WHITE,
        stroke: None,
        shadow: None,
        panel: None,
        parts: Vec::new(),
    })))
}

#[test]
fn a_row_puts_its_children_side_by_side() {
    let mut row = Node::flex(Flex {
        children: vec![block(100.0, 40.0), block(50.0, 80.0)],
        gap: 10.0,
        padding: [5.0, 20.0, 5.0, 20.0],
        align: Place::Center,
        panel: Some(Shape::rounded(8.0).filled(WHITE)),
        ..Flex::default()
    });
    row.x = 300.0;
    row.y = 200.0;
    let list = drawn(&[row]);
    assert_eq!(list.frame.size, [200.0, 90.0]);
    let expected = [
        Rect::new(300.0, 200.0, 500.0, 290.0),
        Rect::new(320.0, 225.0, 420.0, 265.0),
        Rect::new(430.0, 205.0, 480.0, 285.0),
    ];
    assert_eq!(boxes(&list), expected);
}

#[test]
fn free_space_goes_to_whoever_grows() {
    let grown = Node {
        grow: 1.0,
        ..block(0.0, 20.0)
    };
    let row = |children| {
        Node::flex(Flex {
            children,
            justify: Place::Between,
            ..Flex::default()
        })
        .sized(400.0, 20.0)
    };
    let list = drawn(&[row(vec![grown, block(100.0, 20.0)])]);
    assert_eq!(boxes(&list)[0].width(), 300.0);
    let list = drawn(&[row(vec![block(100.0, 20.0), block(100.0, 20.0)])]);
    assert_eq!(boxes(&list)[1].x0, 300.0);
}

#[test]
fn a_hidden_child_keeps_its_place() {
    let hidden = Node {
        is_hidden: true,
        ..block(100.0, 40.0)
    };
    let column = Node::flex(Flex {
        children: vec![hidden, block(100.0, 40.0)],
        is_column: true,
        ..Flex::default()
    });
    assert_eq!(
        boxes(&drawn(&[column])),
        [Rect::new(0.0, 40.0, 100.0, 80.0)]
    );
}

#[test]
fn a_text_wraps_and_aligns_in_its_column() {
    let long = "a sentence that is far too long for a column this narrow";
    let column = Node::flex(Flex {
        children: vec![text(long, TextAlign::Left), text("mid", TextAlign::Center)],
        is_column: true,
        align: Place::Stretch,
        ..Flex::default()
    });
    let column = Node {
        w: Some(300.0),
        ..column
    };
    let all = boxes(&drawn(&[column]));
    assert!(all.iter().all(|one| one.x1 < 302.0), "{all:?}");
    let last = all.last().expect("the short text");
    assert!((last.center().x - 150.0).abs() < 3.0, "{last:?}");
    assert!(last.y0 > 96.0, "{last:?}");
}

#[test]
fn a_box_casts_its_shadow_without_a_picture() {
    let shadow = Some(Shadow {
        x: 0.0,
        y: 10.0,
        blur: 20.0,
        color: Color([0.0, 0.0, 0.0, 1.0]),
    });
    let opaque = Node {
        shadow,
        ..block(100.0, 100.0)
    };
    let list = drawn(&[opaque]);
    assert!(matches!(
        list.commands[..],
        [Command::Soft { .. }, Command::Fill { .. }]
    ));
    let clear = Fill::Solid(Color([1.0, 1.0, 1.0, 0.5]));
    let see_through = Node {
        shadow,
        ..Node::rect(clear).sized(100.0, 100.0)
    };
    let list = drawn(&[see_through]);
    assert!(matches!(
        list.commands[..],
        [
            Command::Clip { .. },
            Command::Soft { .. },
            Command::Unclip,
            Command::Fill { .. }
        ]
    ));
}

#[test]
fn what_does_not_touch_fades_on_its_own() {
    let faded = |second: Node| {
        let mut group = Node::group(vec![block(100.0, 100.0), second]);
        group.opacity = 0.5;
        drawn(&[group])
    };
    let apart = faded(block(100.0, 100.0).at(200.0, 0.0, 100.0, 100.0));
    assert_eq!(apart.commands.len(), 2);
    let over = faded(block(100.0, 100.0).at(50.0, 0.0, 100.0, 100.0));
    assert!(matches!(over.commands[..], [Command::Layer(_)]));
}

#[test]
fn a_clip_bounds_what_is_drawn() {
    let group = Node::new(NodeContent::Group {
        children: vec![block(5000.0, 5000.0)],
        clip: Some(0.0),
        mask: None,
    });
    let list = drawn(&[group.at(100.0, 100.0, 300.0, 200.0)]);
    let bounds = bounds_of(&list.commands);
    assert_eq!(bounds, Some(Rect::new(100.0, 100.0, 400.0, 300.0)));
}

#[test]
fn a_trimmed_line_leaves_the_fill_alone() {
    let mut shape = Shape::new(Outline::Path("M0 0H100V100H0Z".into()))
        .filled(WHITE)
        .stroked(Stroke::new(4.0, WHITE));
    shape.trim = [0.0, 0.25];
    let list = drawn(&[Node::shape(shape.clone())]);
    assert_eq!(boxes(&list)[0], Rect::new(0.0, 0.0, 100.0, 100.0));
    assert!(boxes(&list)[1].height() < 10.0);
    shape.trim = [0.4, 0.4];
    assert_eq!(drawn(&[Node::shape(shape)]).commands.len(), 1);
}

#[test]
fn too_much_is_refused_with_its_place() {
    let mut inner = block(10.0, 10.0);
    inner.x = f64::NAN;
    inner.id = Some("dot".into());
    let refused = refusal(Node::group(vec![block(1.0, 1.0), inner]));
    assert_eq!(refused, "0.dot: every number has to be finite");

    let deep = (0..70).fold(block(1.0, 1.0), |node, _| Node::group(vec![node]));
    assert!(refusal(deep).contains("64 deep"));

    let many = Node::group(vec![block(1.0, 1.0); 20_001]);
    assert!(refusal(many).contains("20000 nodes"));

    let soft = |_| Node {
        blur: 5.0,
        ..Node::shape(Shape::new(Outline::Ellipse).filled(WHITE)).sized(9.0, 9.0)
    };
    assert!(refusal(Node::group((0..33).map(soft).collect())).contains("at most 32"));

    let far = Node {
        blur: 201.0,
        ..block(9.0, 9.0)
    };
    assert!(refusal(far).contains("from 0 to 200"));

    let points: Vec<[f64; 2]> = vec![[0.0; 2]; 5001];
    let dots = Node::new(NodeContent::Particles(Particles {
        points: points.into(),
        size: 2.0,
        colors: vec![Color([1.0; 4])],
    }));
    assert!(refusal(dots).contains("5000 pieces"));

    let path = Node::shape(Shape::new(Outline::Path("M0 0 Q".into())).filled(WHITE));
    assert!(refusal(path).contains("path can't be read"));
}

#[test]
fn every_look_changes_the_digest() {
    let plain = block(100.0, 100.0);
    let glow = Glow {
        blur: 10.0,
        color: None,
        strength: 1.0,
    };
    let tilt = Tilt {
        x: 1.0,
        y: 0.0,
        perspective: 1200.0,
    };
    let changed = [
        Node {
            skew_x: 1.0,
            ..plain.clone()
        },
        Node {
            backdrop_blur: 1.0,
            ..plain.clone()
        },
        Node {
            glow: Some(glow),
            ..plain.clone()
        },
        Node {
            tilt: Some(tilt),
            ..plain.clone()
        },
        Node {
            blend: Blend::Screen,
            ..plain.clone()
        },
    ];
    let own = drawn(&[plain]).digest;
    let others: Vec<u64> = changed.map(|node| drawn(&[node]).digest).into();
    for (index, digest) in others.iter().enumerate() {
        assert_ne!(*digest, own, "{index}");
        assert!(!others[..index].contains(digest), "{index}");
    }
}

#[test]
fn a_named_node_says_where_it_is_and_what_moves_it() {
    let named = |name: &str, x: f64, node: Node| Node {
        id: Some(name.into()),
        x,
        ..node
    };
    let inner = named("inner", 10.0, block(100.0, 50.0));
    let mut outer = named("outer", 200.0, Node::group(vec![block(20.0, 20.0), inner]));
    outer.scale = [2.0, 2.0];
    let nameless = block(30.0, 30.0);
    let after = named("after", 5.0, block(40.0, 40.0));
    let boxes = resolver()
        .boxes(&[outer, nameless, after], CANVAS)
        .expect("can be drawn");
    let told: Vec<_> = boxes.iter().map(|one| (&*one.id, one.depth)).collect();
    assert_eq!(told, [("outer", 0), ("inner", 1), ("after", 0)]);
    assert_eq!(boxes[1].area.size(), (200.0, 100.0).into());
    assert_eq!(boxes[1].way(40.0, -20.0), [20.0, -10.0]);
    assert_eq!(boxes[0].way(40.0, -20.0), [40.0, -20.0]);
    assert!(boxes[1].holds((boxes[1].area.x1 + 3.0, boxes[1].area.y0), 4.0));
}
