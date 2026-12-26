//! The drawn stickers that stretch around or under something. Each is a function of how wide its box
//! is when it is 200 high, so its lines keep their shape.

use std::f64::consts::PI;
use std::fmt::Write as _;

pub const HEIGHT: f64 = 200.0;
const WAVE: f64 = 130.0;

/// A line of one width.
pub struct Stroke {
    pub data: String,
    pub width: f64,
    pub opacity: f64,
    pub is_round: bool,
}

fn round(data: String, width: f64) -> Stroke {
    Stroke {
        data,
        width,
        opacity: 1.0,
        is_round: true,
    }
}

pub fn stroke(id: &str, wide: f64) -> Option<Stroke> {
    let h = HEIGHT;
    let middle = wide / 2.0;
    Some(match id {
        "circle-hand" => round(circle(wide), 12.0),
        "underline" => {
            let at = |index: i32| {
                let share = f64::from(index) / 8.0;
                let bow = 16.0 * share - 18.0 * libm::sin(PI * share);
                [18.0 + (wide - 36.0) * share, h * 0.56 + bow]
            };
            round(smooth(&(0..=8).map(at).collect::<Vec<_>>()), 34.0)
        }
        "underline-double" => {
            let first = format!(
                "M18 {}Q{middle} {} {} {}",
                h * 0.36,
                h * 0.24,
                wide - 18.0,
                h * 0.34
            );
            let second = format!(
                "M{} {}Q{middle} {} {} {}",
                wide * 0.12,
                h * 0.72,
                h * 0.6,
                wide - 30.0,
                h * 0.7
            );
            round(first + &second, 26.0)
        }
        "highlight" => Stroke {
            data: format!("M12 {}L{} {}", h * 0.56, wide - 12.0, h * 0.46),
            width: h * 0.74,
            opacity: 0.6,
            is_round: false,
        },
        "box-hand" => round(
            format!(
                "M16 26L{} 16L{} {}L18 {}L22 10",
                wide - 14.0,
                wide - 22.0,
                h - 14.0,
                h - 22.0
            ),
            12.0,
        ),
        "strike" => round(
            format!(
                "M14 {}Q{middle} {} {} {}",
                h * 0.6,
                h * 0.44,
                wide - 14.0,
                h * 0.4
            ),
            34.0,
        ),
        "cross-out" => round(
            format!(
                "M16 18Q{middle} {} {} {}M{} 20Q{} {} 18 {}",
                h * 0.55,
                wide - 16.0,
                h - 16.0,
                wide - 18.0,
                wide * 0.48,
                h * 0.45,
                h - 18.0
            ),
            16.0,
        ),
        "squiggle" => round(squiggle(wide), 26.0),
        _ => return None,
    })
}

/// Goes round a little more than once and closes in, so that its ends cross.
fn circle(wide: f64) -> String {
    let [across, down] = [wide / 2.0 - 14.0, HEIGHT / 2.0 - 14.0];
    let at = |index: i32| {
        let share = f64::from(index) / 30.0;
        let (sin, cos) = libm::sincos((200.0 + 395.0 * share).to_radians());
        let reach = 1.0 - 0.07 * share + 0.025 * libm::sin(share * 9.0);
        [
            wide / 2.0 + across * reach * cos,
            HEIGHT / 2.0 + down * reach * sin,
        ]
    };
    smooth(&(0..=30).map(at).collect::<Vec<_>>())
}

fn squiggle(wide: f64) -> String {
    let steps = ((wide - 40.0) / WAVE).round().max(2.0) as usize * 4;
    let at = |index: usize| {
        let lift = [0.0, -1.0, 0.0, 1.0][index % 4];
        [
            20.0 + (wide - 40.0) * index as f64 / steps as f64,
            HEIGHT / 2.0 + lift * HEIGHT * 0.26,
        ]
    };
    smooth(&(0..=steps).map(at).collect::<Vec<_>>())
}

/// A curve through all the points (Catmull-Rom).
fn smooth(points: &[[f64; 2]]) -> String {
    let mut data = format!("M{} {}", points[0][0], points[0][1]);
    for index in 1..points.len() {
        let [from, to] = [points[index - 1], points[index]];
        let before = index.checked_sub(2).map_or(from, |index| points[index]);
        let after = points.get(index + 1).copied().unwrap_or(to);
        let first = [0, 1].map(|side| from[side] + (to[side] - before[side]) / 6.0);
        let second = [0, 1].map(|side| to[side] - (after[side] - from[side]) / 6.0);
        let _ = write!(data, "C");
        for [x, y] in [first, second, to] {
            let _ = write!(data, "{x} {y} ");
        }
    }
    data
}
