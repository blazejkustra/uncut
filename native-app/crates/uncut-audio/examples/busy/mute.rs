//! From the call until the first sample without the muted sound.

use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use serde_json::json;
use uncut_audio::{HostTime, LiveMix, RATE};
use uncut_core::Timeline;

use crate::changes::{EVERY, STEPS};
use crate::speaker::{Callback, PERIOD, play};
use crate::{dressed, project, track};

const LIMIT: Duration = Duration::from_millis(15);
const ROUNDS: usize = 3;
const MUTES: u32 = 100;
/// Longer than the mix is ahead.
const SETTLED: Duration = Duration::from_millis(300);
/// The level of one sound of the two.
const ALONE: f32 = 0.4;

/// Whether all mutes of a round stay under the limit. When there are tracks with effects, their
/// settings change all the while.
pub fn is_heard_in_time(changing: usize) -> bool {
    (0..ROUNDS).any(|_| slowest_mute(changing) < LIMIT)
}

fn slowest_mute(changing: usize) -> Duration {
    let steps = |is_muted: bool| -> Vec<_> {
        (0..STEPS)
            .map(|step| {
                let amount = step as f64 / STEPS as f64;
                let others = (0..changing).map(|k| dressed(&format!("t{k}"), "silence", amount));
                let sounds = [
                    track("a", "sound", json!({})),
                    track("b", "sound", json!({ "mute": is_muted })),
                ];
                project(&others.chain(sounds).collect::<Vec<_>>())
            })
            .collect()
    };
    let (both, one) = (steps(false), steps(true));
    let (live, heard) = play(Arc::clone(&both[0]), |_| ALONE);
    let mut delays = Vec::new();
    for round in 0..MUTES {
        show(&live, &both, changing > 0);
        sleep(PERIOD * round / MUTES);
        heard.take();
        let asked = HostTime::now();
        show(&live, &one, changing > 0);
        delays.push(quiet_after(asked, &heard.take()));
    }
    delays.sort_unstable();
    let at = |share: usize| delays[(delays.len() - 1) * share / 100];
    let (median, late, slowest) = (at(50), at(95), at(100));
    println!(
        "{MUTES} mutes, {changing} tracks changing: median {median:.1?}, 95 % within {late:.1?}, slowest {slowest:.1?}"
    );
    slowest
}

/// The first change at once, and the others as a slider sends them.
fn show(live: &LiveMix, steps: &[Arc<Timeline>], is_changing: bool) {
    let until = Instant::now() + SETTLED;
    let count = if is_changing { usize::MAX } else { 1 };
    for timeline in steps.iter().cycle().take(count) {
        live.show(Arc::clone(timeline), Arc::default());
        if is_changing {
            sleep(EVERY);
        }
        if Instant::now() >= until {
            return;
        }
    }
    sleep(until - Instant::now());
}

fn quiet_after(asked: HostTime, callbacks: &[Callback]) -> Duration {
    let is_quiet = |sample: &f32| *sample < ALONE * 1.01;
    let quiet = callbacks.iter().find_map(|(given, sound)| {
        let first = sound.iter().position(is_quiet)?;
        Some(given.after(first as f64 / f64::from(RATE)))
    });
    let quiet = quiet.expect("the mute is heard");
    Duration::from_nanos(quiet.0.saturating_sub(asked.0))
}
