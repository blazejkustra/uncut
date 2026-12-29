//! Solids, globes and the parts of Uncut's own interface, as the documentation has them.

mod common;

use common::Desk;
use uncut_scene::{Camera, Color, Environment, Form, Node, NodeContent, Space};

fn space_of(node: &Node) -> &Space {
    match &node.content {
        NodeContent::Space(space) => space,
        _ => panic!("a scene3d"),
    }
}

#[test]
fn solids_are_read_with_their_defaults() {
    let desk = Desk::new();
    let node = desk.node(
        "return scene3d({ w: 800, h: 450, lights: [{ position: [1, 2, 3], shadow: true }] }, [
            group3d({ rotation: [0, 90, 0] }, [box3d({ size: [1, 2, 3], position: [0, 1, 0] })]),
            sphere3d({ out: 0 }),
            cylinder3d({ radius: [0, 0.4], material: { color: '#ff0000', opacity: 0.5 } }),
            text3d({ text: 'Hi', chars: (i) => ({ position: [0, i, 0], color: '#00ff00' }) }),
        ])",
    );
    let space = space_of(&node);
    assert_eq!(space.camera, Camera::default());
    assert_eq!(space.environment, Environment::Studio);
    assert!(space.lamps[0].casts_shadow && !space.lamps[0].is_point);
    let [group, cone, letters] = &space.solids[..] else {
        panic!("three solids, the fourth has gone");
    };
    let Form::Group(inside) = &group.form else {
        panic!("a group");
    };
    assert_eq!(inside[0].pose.position, [0.0, 1.0, 0.0]);
    assert_eq!(cone.material.color, Color([1.0, 0.0, 0.0, 0.5]));
    let Form::Letters(letters) = &letters.form else {
        panic!("letters");
    };
    assert_eq!((letters.text.style.size, letters.depth), (0.5, 0.2));
    assert_eq!(letters.moves[1].pose.position, [0.0, 1.0, 0.0]);
}

#[test]
fn a_solid_that_cannot_be_drawn_says_why() {
    let desk = Desk::new();
    for (body, expected) in [
        ("return box3d({ size: [1, 1, 1] })", "scene3d"),
        (
            "return scene3d({ w: 9, h: 9 }, [rect({ w: 1, h: 1 })])",
            "plane3d",
        ),
        (
            "return scene3d({ w: 9, h: 9 }, [sphere3d({ x: 1 })])",
            "position",
        ),
        (
            "return scene3d({ w: 9, h: 9 }, [sphere3d({ color: '#fff' })])",
            "material",
        ),
        (
            "return scene3d({ w: 9, h: 9 }, [box3d({ size: [1, 0, 1] })])",
            "above 0",
        ),
    ] {
        let refusal = desk.refusal(body);
        assert!(refusal.contains(expected), "{body}: {refusal}");
    }
}

/// The rim of a globe is as far from its middle as `globePoint` says.
#[test]
fn a_place_on_the_globe_is_found_where_it_is_drawn() {
    let desk = Desk::new();
    let node = desk.node(
        "const earth = { x: 900, y: 500, r: 200, rotation: 30, tilt: 0 };
        const [middle, east, behind] = [[0, 30], [0, 120], [0, 210]].map((at) => globePoint(earth, at));
        return rect({ x: middle.x, y: middle.y, w: east.x, h: east.y, opacity: middle.front, blur: behind.front < 0 ? 1 : 0 })",
    );
    let near = |a: f64, b: f64| (a - b).abs() < 0.01;
    assert!(
        near(node.x, 900.0) && near(node.y, 500.0),
        "{} {}",
        node.x,
        node.y
    );
    let east = (node.w.unwrap(), node.h.unwrap());
    assert!(near(east.0, 1100.0) && near(east.1, 500.0), "{east:?}");
    assert!(near(node.opacity, 1.0) && node.blur == 1.0);
}

#[test]
fn every_part_of_the_interface_draws_and_tells_where_it_lies() {
    let desk = Desk::new();
    let drawn = desk.draw(
        "return Object.keys(ui).filter((name) => !['frame', 'colors'].includes(name)).map((name) => ui[name]({ x: 5 }))",
        0.0,
    );
    assert!(drawn.expect("every part").nodes.len() > 15);

    let node = desk.node(
        "const props = { x: 100, y: 50, scale: 2, timeline: { clips: [{ start: 0, duration: 5 }] } };
        const clip = ui.frame('editor', props, 'timeline.clip.0');
        const lane = ui.frame('timeline', props.timeline, 'clip.0');
        return rect({ x: clip.x - 2 * lane.x, y: clip.y - 2 * lane.y, w: clip.w / lane.w, h: 1 })",
    );
    assert_eq!(
        (node.x, node.y, node.w),
        (100.0, 50.0 + 2.0 * 592.0, Some(2.0))
    );

    let refusal = desk.refusal("return ui.timeline({ clip: [] })");
    assert!(refusal.contains("no field \"clip\""), "{refusal}");
    let refusal = desk.refusal("return rect(ui.frame('editor', {}, 'agent.sent'))");
    assert!(refusal.contains("agent.composer.send"), "{refusal}");
}
