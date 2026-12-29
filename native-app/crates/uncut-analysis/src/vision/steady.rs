//! Mattes come frame by frame, so they flicker: a hand is there, gone, and there again. A frame that
//! loses most of what the ones around it keep takes the matte before it, and every pixel takes the
//! middle one of three frames. An edge that moves stays where it is, without a trail.

use std::collections::VecDeque;

/// A matte that falls away comes back within so many seconds, or it is taken at its word.
const LONGEST_DROP: f64 = 0.5;
/// Shares of what was kept before: this little is a drop, and this much is back.
const DROPPED: f64 = 0.3;
const BACK: f64 = 0.6;
/// Less of a picture than this is nobody.
const LEAST: f64 = 0.005;

pub struct Shot {
    pub seconds: f64,
    /// Where the next one takes over.
    pub until: f64,
    pub alpha: Vec<u8>,
    /// It is the first of another shot.
    pub is_cut: bool,
}

struct Held {
    shot: Shot,
    area: f64,
}

/// Takes the frames in order and gives them back in order, a little later.
#[derive(Default)]
pub struct Steady {
    waiting: VecDeque<Held>,
    good: Option<Held>,
    /// The last one that was given back, before its pixels were mixed, and the one after it.
    before: Option<Shot>,
    current: Option<Shot>,
}

impl Steady {
    pub fn push(&mut self, shot: Shot) -> Vec<Shot> {
        let seconds = shot.seconds;
        self.waiting.push_back(Held {
            area: area_of(&shot.alpha),
            shot,
        });
        let is_ripe = |held: &Held| seconds - held.shot.seconds > LONGEST_DROP;
        let mut done = Vec::new();
        while self.waiting.front().is_some_and(is_ripe) {
            done.extend(self.next());
        }
        done
    }

    pub fn finish(mut self) -> Vec<Shot> {
        let mut done = Vec::new();
        while !self.waiting.is_empty() {
            done.extend(self.next());
        }
        done.extend(self.mix(None));
        done
    }

    fn next(&mut self) -> Option<Shot> {
        let mut first = self.waiting.pop_front()?;
        if first.shot.is_cut {
            self.good = None;
        }
        match self
            .good
            .as_ref()
            .filter(|good| self.comes_back(good, &first))
        {
            Some(good) => first.shot.alpha.clone_from(&good.shot.alpha),
            None => {
                self.good = (first.area >= LEAST).then(|| Held {
                    area: first.area,
                    shot: Shot {
                        alpha: first.shot.alpha.clone(),
                        ..first.shot
                    },
                });
            }
        }
        self.mix(Some(first.shot))
    }

    fn comes_back(&self, good: &Held, first: &Held) -> bool {
        if first.area >= DROPPED * good.area {
            return false;
        }
        let same_shot = self.waiting.iter().take_while(|later| !later.shot.is_cut);
        let mut soon =
            same_shot.take_while(|later| later.shot.seconds - good.shot.seconds <= LONGEST_DROP);
        soon.any(|later| later.area >= BACK * good.area)
    }

    /// Gives back the frame before `next`, with the middle one of three at each pixel.
    fn mix(&mut self, next: Option<Shot>) -> Option<Shot> {
        let Some(current) = self.current.take() else {
            self.current = next;
            return None;
        };
        let before = self.before.take().filter(|_| !current.is_cut);
        let after = next.as_ref().filter(|next| !next.is_cut);
        let mixed = before.zip(after).map(|(before, after)| {
            let pixels = before.alpha.iter().zip(&current.alpha).zip(&after.alpha);
            let middle = pixels.map(|((a, b), c)| (*a).min(*b).max((*a).max(*b).min(*c)));
            middle.collect()
        });
        let done = Shot {
            alpha: mixed.unwrap_or_else(|| current.alpha.clone()),
            ..current
        };
        self.before = Some(current);
        self.current = next;
        Some(done)
    }
}

fn area_of(alpha: &[u8]) -> f64 {
    let sum: u64 = alpha.iter().map(|pixel| u64::from(*pixel)).sum();
    sum as f64 / (alpha.len().max(1) as f64 * 255.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steadied(frames: &[(u8, bool)]) -> Vec<u8> {
        let mut steady = Steady::default();
        let shot = |(at, (level, is_cut)): (usize, &(u8, bool))| Shot {
            seconds: at as f64 / 10.0,
            until: (at + 1) as f64 / 10.0,
            alpha: vec![*level; 16],
            is_cut: *is_cut,
        };
        let mut done = Vec::new();
        for frame in frames.iter().enumerate().map(shot) {
            done.extend(steady.push(frame));
        }
        done.extend(steady.finish());
        let order: Vec<_> = done
            .iter()
            .map(|shot| (shot.seconds * 10.0).round() as usize)
            .collect();
        assert_eq!(order, (0..frames.len()).collect::<Vec<_>>());
        done.iter().map(|shot| shot.alpha[0]).collect()
    }

    #[test]
    fn a_person_that_blinks_out_is_held_and_one_that_leaves_is_let_go() {
        let blink = [
            (200, false),
            (200, false),
            (0, false),
            (10, false),
            (200, false),
            (200, false),
        ];
        assert_eq!(steadied(&blink), [200; 6]);
        let mut leaves = vec![(200, false); 2];
        leaves.extend([(0, false); 8]);
        assert_eq!(steadied(&leaves)[2..], [0; 8]);
        let cut = [
            (200, false),
            (200, false),
            (0, true),
            (0, false),
            (200, true),
            (200, false),
        ];
        assert_eq!(steadied(&cut), [200, 200, 0, 0, 200, 200]);
    }
}
