use std::f64::consts::TAU;

use uncut_scene::Node;

use crate::parts::{Css, DARK, Draw, MIDDLE, Posed, Props, back_out, ease_out, evenly};
use crate::stickers::{ArtLook, art_node};
use crate::words::Words;

const EMOJI: &str = "🔥";
const MOST_TILT: f64 = 45.0;
/// Ways in with their length in seconds.
const ENTERS: [(&str, f64); 5] = [
    ("pop", 0.5),
    ("draw", 0.8),
    ("slide", 0.4),
    ("fade", 0.3),
    ("none", 0.0),
];
/// Moves that go on, with the seconds until they repeat.
const LOOPS: [(&str, f64); 4] = [
    ("wiggle", 0.7),
    ("float", 2.0),
    ("pulse", 1.0),
    ("spin", 4.0),
];

/// How a sticker is moved at one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Pose {
    scale: f64,
    /// Degrees.
    turn: f64,
    /// Down, against its size.
    down: f64,
    opacity: f64,
    drawn: f64,
}

pub fn draw(draw: &Draw) -> Node {
    let pose = pose_of(draw.props, draw.local, draw.fps);
    let side = draw.w.min(draw.h);
    let art = draw.props.text("art");
    let look = ArtLook {
        color: Some(draw.color("color", Css(""))).filter(|color| !color.0.is_empty()),
        text: draw.props.get_text("text").filter(|text| !text.is_empty()),
        drawn: pose.drawn,
        scale: pose.scale,
    };
    let sticker = match art_node(art, &look, [draw.w, draw.h]) {
        Some(_) if pose.drawn <= 0.0 => return draw.whole(Vec::new()),
        Some(art) => art,
        None => emoji(draw, side),
    };
    let whole = draw.whole(vec![sticker]);
    let posed = whole.posed_there(MIDDLE, evenly(pose.scale), pose.turn);
    let posed = posed.shifted(0.0, pose.down * side).faded(pose.opacity);
    draw.whole(vec![posed])
}

fn emoji(draw: &Draw, side: f64) -> Node {
    let emoji = draw.props.text("emoji");
    let emoji = if emoji.is_empty() { EMOJI } else { emoji };
    let count = emoji.chars().count() as f64;
    let size = side * 0.8 / (count * 0.85).max(1.0);
    let letters = Words::new(emoji, size, 400.0, DARK.color());
    draw.in_the_middle(letters.emoji_first().line_height(1.0).node())
}

fn enter_of(props: Props) -> &'static str {
    let own = props.text("enter");
    let known = ENTERS.iter().find(|(name, _)| *name == own);
    match known {
        Some((name, _)) => name,
        None if props.is_off("pop") => "none",
        None => "pop",
    }
}

fn seconds_of(moves: &[(&str, f64)], name: &str) -> Option<f64> {
    let known = moves.iter().find(|(known, _)| *known == name);
    known.map(|(_, seconds)| *seconds)
}

/// Its way in, then its loop, which repeats in whole frames.
fn pose_of(props: Props, local: f64, fps: f64) -> Pose {
    let enter = enter_of(props);
    let tilt = props.number("tilt", 0.0).clamp(-MOST_TILT, MOST_TILT);
    let frames = |seconds: f64| uncut_compat::number::round(seconds * fps);
    let entering = match enter {
        "none" => 0.0,
        enter => frames(seconds_of(&ENTERS, enter).unwrap_or_default()).max(1.0),
    };
    let share = if entering > 0.0 {
        (local / entering).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut pose = Pose {
        scale: 1.0,
        turn: tilt,
        down: 0.0,
        opacity: 1.0,
        drawn: 1.0,
    };
    match enter {
        "pop" => {
            pose.scale = back_out(share).max(0.0);
            pose.turn = tilt * back_out(share);
        }
        "slide" => {
            pose.down = (1.0 - ease_out(share)) * 0.3;
            pose.opacity = ease_out(share);
        }
        "fade" => pose.opacity = ease_out(share),
        "draw" => pose.drawn = share,
        _ => {}
    }
    let name = props.text("loop");
    if let Some(seconds) = seconds_of(&LOOPS, name) {
        let period = frames(seconds).max(2.0);
        let phase = ((local - entering).max(0.0) % period) / period;
        let wave = libm::sin(phase * TAU);
        match name {
            "wiggle" => pose.turn += 7.0 * wave,
            "float" => pose.down -= 0.04 * wave,
            "pulse" => pose.scale *= 1.0 + 0.07 * wave,
            _ => pose.turn += 360.0 * phase,
        }
    }
    pose
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use uncut_model::Object;

    use super::*;

    fn pose(props: serde_json::Value, frame: f64) -> Pose {
        let props: Object = serde_json::from_value(props).unwrap();
        pose_of(Props(Some(&props)), frame, 30.0)
    }

    #[test]
    fn a_loop_starts_once_the_sticker_is_in_and_repeats() {
        let wiggle = json!({ "enter": "none", "loop": "wiggle" });
        assert_eq!(pose(wiggle.clone(), 4.0), pose(wiggle, 25.0));
        let spin = json!({ "enter": "slide", "loop": "spin", "tilt": 10 });
        assert_eq!(pose(spin.clone(), 12.0).turn, 10.0);
        assert_eq!(pose(spin, 72.0).turn, 190.0);
    }

    #[test]
    fn the_older_switch_turns_the_pop_off() {
        assert_eq!(pose(json!({ "pop": false }), 0.0).scale, 1.0);
        assert!(pose(json!({}), 0.0).scale < 1e-9);
    }
}
