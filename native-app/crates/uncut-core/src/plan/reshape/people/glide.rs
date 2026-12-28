//! A long move of the camera goes as fast as the person walks. It only starts and ends softly.

use std::mem::replace;

use uncut_model::KeyEase;

use crate::plan::reframe::Stop;

/// The seconds in which the camera gets as fast as the person, and stands again.
const RAMP: f64 = 0.8;
/// A cubic ramp covers this share of the way that the full speed covers in the same time.
const RAMP_WAY: f64 = 1.0 / 3.0;
/// The person comes no further off the middle than this share of the window, until the camera
/// changes its speed.
const LAG: f64 = 0.1;

pub(super) fn glide(path: &[f64], stops: Vec<Stop>, window: f64, fps: f64) -> Vec<Stop> {
    let ramp = (RAMP * fps).round().max(1.0) as usize;
    let last = path.len().saturating_sub(1);
    let mut glided: Vec<Stop> = Vec::new();
    let mut stops = stops.into_iter().peekable();
    while let Some(stop) = stops.next() {
        let is_long = |to: &Stop| to.frame - stop.frame > 2 * ramp;
        let Some(mut to) = stops.next_if(|to| stop.ease == KeyEase::InOut && is_long(to)) else {
            glided.push(stop);
            continue;
        };
        let earliest = glided.last().map_or(stop.frame, |rest| rest.frame);
        let latest = stops.peek().map_or(last, |next| next.frame - 1);
        let ease = replace(&mut to.ease, KeyEase::Linear);
        let walk = Walk {
            path,
            from: stop,
            to,
            ramp,
        };
        let moves = walk.stops((earliest, latest), LAG * window);
        glided.retain(|rest| rest.frame < moves[0].frame);
        glided.extend(moves);
        if let Some(end) = glided.last_mut() {
            end.ease = ease;
        }
    }
    glided
}

struct Walk<'a> {
    path: &'a [f64],
    from: Stop,
    to: Stop,
    ramp: usize,
}

impl Walk<'_> {
    fn stops(self, (earliest, latest): (usize, usize), lag: f64) -> Vec<Stop> {
        let (from, to) = (self.from.frame, self.to.frame);
        let way = self.speed() * self.ramp as f64 * RAMP_WAY;
        let has_gone = |at: &usize| (self.path[*at] - self.from.middle).abs() >= way.abs();
        let is_there = |at: &usize| (self.to.middle - self.path[*at]).abs() < way.abs();
        let runs = (from..to).find(has_gone).unwrap_or(from);
        let slows = (runs..to).find(is_there).unwrap_or(to);
        let on_path = |frame: usize, ease| Stop {
            frame,
            middle: self.path[frame],
            ease,
        };
        let mut stops = match runs.checked_sub(self.ramp).filter(|at| *at >= earliest) {
            Some(frame) => vec![
                Stop {
                    frame,
                    middle: self.from.middle,
                    ease: KeyEase::In,
                },
                on_path(runs, KeyEase::Linear),
            ],
            None => vec![on_path(earliest, KeyEase::Linear)],
        };
        let end = slows + self.ramp;
        let steady = match end <= latest {
            true => slows,
            false => to,
        };
        let begin = stops[stops.len() - 1].frame;
        let bends = bends(self.path, begin, steady, lag);
        stops.extend(bends.into_iter().map(|at| on_path(at, KeyEase::Linear)));
        if end <= latest {
            stops.push(on_path(slows, KeyEase::Out));
            stops.push(Stop {
                frame: end,
                ..self.to
            });
        } else {
            stops.push(self.to);
        }
        stops
    }

    /// Per frame, in the middle of the move.
    fn speed(&self) -> f64 {
        let length = self.to.frame - self.from.frame;
        let (one, other) = (self.from.frame + length / 4, self.to.frame - length / 4);
        (self.path[other] - self.path[one]) / (other - one) as f64
    }
}

/// The frames between two others at which a steady camera would be too far from the path.
fn bends(path: &[f64], from: usize, to: usize, lag: f64) -> Vec<usize> {
    let away = |at: usize| {
        let share = (at - from) as f64 / (to - from) as f64;
        (path[at] - path[from] - (path[to] - path[from]) * share).abs()
    };
    let furthest = (from + 1..to).max_by(|one, other| away(*one).total_cmp(&away(*other)));
    let Some(at) = furthest.filter(|at| away(*at) > lag) else {
        return Vec::new();
    };
    let mut all = bends(path, from, at, lag);
    all.push(at);
    all.extend(bends(path, at, to, lag));
    all
}
