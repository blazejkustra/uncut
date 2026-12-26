//! How large the lanes decode, how far ahead, and which play a proxy, so that the decoders stay
//! within the memory playback may use.

use uncut_media::{PixelLayout, fitted};

const MEGABYTE: u64 = 1024 * 1024;
/// What the Mac's decoder process may be expected to hold while something plays.
pub const PLAYBACK_LIMIT: u64 = 600 * MEGABYTE;
/// Measured while lanes of 720p to 4K came and went: this much for the process, this much for every
/// decoder, and three quarters more than the pictures we know of.
const BYTES_FOR_ITSELF: u64 = 18 * MEGABYTE;
const BYTES_PER_DECODER: u64 = 8 * MEGABYTE;
/// Frames ready for a lane on screen and for a coming one, with the one shown.
pub const AHEAD_ON_SCREEN: usize = 6;
pub const AHEAD_FOR_COMING: usize = 2;
/// From two sources with a longer side than this on, they are decoded smaller.
const LARGE_SIDE: u32 = 1920;
/// A decoder for a proxy and its frames, at 1280×720.
const PROXY_BYTES: u64 = 30 * MEGABYTE;

/// What a lane would cost.
#[derive(Clone, Copy, Debug)]
pub struct Load {
    pub is_on_screen: bool,
    /// One picture, so there is nothing ahead of it.
    pub is_still: bool,
    /// It isn't in the middle of a shot, so its file may change.
    pub may_switch: bool,
    /// The size it decodes at now, which stays in the middle of a shot.
    pub size: Option<(u32, u32)>,
    pub has_proxy: bool,
    pub reference_bytes: u64,
    pub layout: PixelLayout,
    /// Both before the source's rotation.
    pub source: (u32, u32),
    pub drawn: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Share {
    /// `None` is the source's.
    pub size: Option<(u32, u32)>,
    pub ahead: usize,
    pub plays_proxy: bool,
    /// A coming lane that isn't opened yet.
    pub has_to_wait: bool,
}

/// Lanes on screen first, then the coming ones by when they begin. The sizes come down first, then
/// the coming lanes, then proxies take over. If that isn't enough the originals play on. A picture
/// that has the screen for itself is never decoded at less than twice its size, below which it
/// visibly loses colour.
pub fn share_out(loads: &[Load], limit: u64) -> Vec<Share> {
    let is_large = |load: &&Load| load.source.0.max(load.source.1) > LARGE_SIDE;
    let on_screen = loads.iter().filter(|load| load.is_on_screen);
    let is_alone = on_screen.clone().count() <= 1;
    let has_many_large = on_screen.filter(is_large).count() > 1;
    let mut shares: Vec<_> = loads
        .iter()
        .map(|load| Share {
            size: match load.may_switch {
                false => load.size,
                true if has_many_large && is_large(&load) => sized(load, 2),
                true => None,
            },
            ahead: match (load.is_still, load.is_on_screen) {
                (true, _) => 1,
                (false, true) => AHEAD_ON_SCREEN,
                (false, false) => AHEAD_FOR_COMING,
            },
            plays_proxy: false,
            has_to_wait: false,
        })
        .collect();
    let fits = |shares: &[Share]| expected(loads, shares) <= limit;
    for times in [2, 1] {
        if fits(&shares) {
            return shares;
        }
        if times == 1 && is_alone {
            break;
        }
        let switchable = loads.iter().zip(&mut shares);
        for (load, share) in switchable.filter(|(load, _)| load.may_switch) {
            share.size = sized(load, times);
        }
    }
    let coming = loads.iter().position(|load| !load.is_on_screen);
    if let Some(coming) = coming {
        if !fits(&shares) {
            shares[coming..]
                .iter_mut()
                .for_each(|share| share.ahead = 1);
        }
        for later in (coming + 1..shares.len()).rev() {
            if fits(&shares) {
                break;
            }
            shares[later].has_to_wait = true;
        }
    }
    while !fits(&shares) {
        let Some(largest) = largest_with_proxy(loads, &shares) else {
            break;
        };
        shares[largest].plays_proxy = true;
    }
    shares
}

/// What the decoders are expected to hold.
pub fn expected(loads: &[Load], shares: &[Share]) -> u64 {
    let costs = loads.iter().zip(shares);
    let lanes: u64 = costs.map(|(load, share)| cost(load, share)).sum();
    BYTES_FOR_ITSELF + lanes
}

fn cost(load: &Load, share: &Share) -> u64 {
    if share.has_to_wait {
        return 0;
    }
    if share.plays_proxy {
        return PROXY_BYTES;
    }
    let size = share.size.unwrap_or(load.source);
    let pictures = load.reference_bytes + share.ahead as u64 * load.layout.frame_bytes(size);
    held_for(1, pictures)
}

fn held_for(decoders: u64, picture_bytes: u64) -> u64 {
    decoders * BYTES_PER_DECODER + picture_bytes * 7 / 4
}

fn sized(load: &Load, times: u32) -> Option<(u32, u32)> {
    let (width, height) = load.drawn;
    fitted(load.source, Some((width * times, height * times)))
}

/// Among equals the one drawn smallest.
fn largest_with_proxy(loads: &[Load], shares: &[Share]) -> Option<usize> {
    let area = |(width, height): (u32, u32)| u64::from(width) * u64::from(height);
    let candidates = (0..loads.len()).filter(|index| {
        let (load, share) = (&loads[*index], &shares[*index]);
        let would_help = cost(load, share) > PROXY_BYTES;
        load.has_proxy && load.may_switch && !share.plays_proxy && would_help
    });
    candidates.max_by_key(|index| {
        let load = &loads[*index];
        let is_small = std::cmp::Reverse(area(load.drawn));
        (cost(load, &shares[*index]), is_small)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UHD: (u32, u32) = (3840, 2160);

    fn load(is_on_screen: bool, source: (u32, u32), drawn: (u32, u32)) -> Load {
        Load {
            is_on_screen,
            is_still: false,
            may_switch: true,
            size: None,
            has_proxy: false,
            reference_bytes: 6 * PixelLayout::P010.frame_bytes(source),
            layout: PixelLayout::P010,
            source,
            drawn,
        }
    }

    #[test]
    fn one_large_lane_plays_at_its_own_size() {
        let loads = [load(true, UHD, (960, 540)), load(false, UHD, (960, 540))];
        let alone = share_out(&loads[..1], PLAYBACK_LIMIT);
        assert_eq!((alone[0].size, alone[0].ahead), (None, 6));
        let roomy = share_out(&loads, u64::MAX);
        assert_eq!((roomy[0].size, roomy[1].size), (None, None));
        assert_eq!((roomy[0].ahead, roomy[1].ahead), (6, 2));
        let crowded = share_out(&loads, 0);
        assert!(crowded.iter().all(|share| share.size == Some((1920, 1080))));
    }

    #[test]
    fn two_large_lanes_decode_at_twice_the_size_they_are_drawn_at() {
        let loads = [load(true, UHD, (960, 540)), load(true, UHD, (480, 270))];
        let shares = share_out(&loads, u64::MAX);
        assert_eq!(shares[0].size, Some((1920, 1080)));
        assert_eq!(shares[1].size, Some((960, 540)));
    }

    #[test]
    fn in_the_middle_of_a_shot_the_size_stays() {
        let mut loads = [load(true, UHD, (960, 540)), load(true, UHD, (480, 270))];
        loads[0].may_switch = false;
        let shares = share_out(&loads, 0);
        assert_eq!((shares[0].size, shares[1].size), (None, Some((480, 270))));
    }

    #[test]
    fn over_the_limit_the_size_goes_first_then_frames_then_lanes_then_proxies() {
        let mut loads = vec![load(true, UHD, (960, 540)); 2];
        loads.extend([load(false, UHD, (960, 540)); 3]);
        let half = PixelLayout::P010.frame_bytes((960, 540));
        let room_for = |lanes: u64, frames: u64| {
            let pictures = lanes * loads[0].reference_bytes + frames * half;
            BYTES_FOR_ITSELF + held_for(lanes, pictures)
        };

        let shares = share_out(&loads, room_for(5, 18));
        assert!(shares.iter().all(|share| share.size == Some((960, 540))));
        assert!(shares.iter().all(|share| !share.has_to_wait));

        let shares = share_out(&loads, room_for(5, 15));
        assert_eq!(shares.iter().map(|it| it.ahead).sum::<usize>(), 15);

        let shares = share_out(&loads, room_for(4, 14));
        let waiting: Vec<_> = shares.iter().map(|share| share.has_to_wait).collect();
        assert_eq!(waiting, [false, false, false, false, true]);

        let tight = room_for(1, 0);
        let six_at_full_size = 6 * 16;
        let two_and_a_proxy = room_for(2, six_at_full_size + 1) + PROXY_BYTES;
        let crowded = share_out(&loads, tight);
        assert!(crowded.iter().all(|share| !share.plays_proxy));
        assert!(crowded[3].has_to_wait && !crowded[2].has_to_wait);
        for load in &mut loads {
            load.has_proxy = true;
        }
        loads[1].drawn = (480, 270);
        loads[0].may_switch = false;
        let shares = share_out(&loads, two_and_a_proxy);
        let proxies: Vec<_> = shares.iter().map(|share| share.plays_proxy).collect();
        assert!(!proxies[0]);
        assert_eq!(proxies.iter().filter(|plays| **plays).count(), 1);
    }
}
