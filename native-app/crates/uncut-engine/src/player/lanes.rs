//! A decoder for every clip that shows or is about to.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use uncut_core::Timeline;
use uncut_media::{
    Decoders, FrameSource, LaneOptions, MediaAddress, MediaError, MediaFile, MediaTime,
    PixelLayout, Wake,
};
use uncut_model::Id;

use super::budget::{
    AHEAD_ON_SCREEN, Load, PLAYBACK_LIMIT, PROXY_BYTES, Share, held_by, share_out, spare_that_fit,
};
use super::cast::{Part, cast};
use super::link::{Feed, Slot};
use super::transport::Moment;
use crate::MediaLibrary;
use crate::files::{Asked, Files};

/// Frames after the one shown while something is dragged.
const AHEAD_IN_A_DRAG: usize = 3;
/// Lanes nobody needs now that stay open while nothing plays, for the way back.
const MOST_SPARE: usize = 4;
/// A lane that has fewer frames ready than this for so long can't keep up.
const FEW_READY: usize = 2;
const STARVED_AFTER: Duration = Duration::from_millis(500);

pub struct Lanes {
    decoders: Arc<dyn Decoders>,
    files: Arc<Files>,
    library: Arc<dyn MediaLibrary>,
    /// Called when a file has been opened.
    tell_opened: Arc<dyn Fn() + Send + Sync>,
    /// Called when a frame came that was missed.
    wake: Wake,
    roles: Vec<Role>,
    spare: Vec<Open>,
    situation: Option<Situation>,
    bad_proxies: HashSet<MediaAddress>,
    troubles: Vec<(Id, MediaError)>,
}

/// A clip and its lane.
struct Role {
    part: Part,
    share: Option<Share>,
    lane: Option<Open>,
    successor: Option<Open>,
    is_lost: bool,
    hungry_since: Option<Instant>,
    is_starved: bool,
}

struct Open {
    address: MediaAddress,
    source: Arc<dyn FrameSource>,
    is_proxy: bool,
    size: Option<(u32, u32)>,
    ahead: usize,
    reference_bytes: u64,
    layout: PixelLayout,
}

/// A file that is open.
#[derive(Clone)]
struct Tape {
    address: MediaAddress,
    file: Arc<MediaFile>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Rest,
    Drag,
    Play,
}

/// What the shares were made for. While it stays, so do they: nothing changes within a shot.
#[derive(Clone, Debug, PartialEq)]
struct Situation {
    mode: Mode,
    jumps: u64,
    /// The clips in their order, whether each is on screen and has its file, a proxy, and hunger.
    clips: Vec<(Id, [bool; 4])>,
}

impl Mode {
    fn of(moment: &Moment) -> Self {
        if moment.is_dragged {
            Self::Drag
        } else if moment.rate != 0.0 {
            Self::Play
        } else {
            Self::Rest
        }
    }
}

impl Lanes {
    pub fn new(
        decoders: Arc<dyn Decoders>,
        files: Arc<Files>,
        library: Arc<dyn MediaLibrary>,
        tell_opened: Arc<dyn Fn() + Send + Sync>,
        wake: Wake,
    ) -> Self {
        Self {
            decoders,
            files,
            library,
            tell_opened,
            wake,
            roles: Vec::new(),
            spare: Vec::new(),
            situation: None,
            bad_proxies: HashSet::new(),
            troubles: Vec::new(),
        }
    }

    /// Another program, or a new revision of it.
    pub fn start_over(&mut self) {
        self.situation = None;
        self.try_lost_again();
    }

    /// Returns whether a clip had no pictures.
    pub fn try_lost_again(&mut self) -> bool {
        let lost = self.roles.iter_mut().filter(|role| role.is_lost);
        lost.map(|role| role.is_lost = false).count() > 0
    }

    /// Closes everything.
    pub fn clear(&mut self) {
        self.roles.clear();
        self.spare.clear();
        self.situation = None;
    }

    /// Nothing has played for a while.
    pub fn close_spare(&mut self) {
        self.spare.clear();
    }

    /// Of the files that are open for a lane.
    pub fn addresses(&self) -> Vec<MediaAddress> {
        let lanes = self
            .roles
            .iter()
            .flat_map(|role| role.lane.iter().chain(&role.successor));
        lanes
            .chain(&self.spare)
            .map(|open| open.address.clone())
            .collect()
    }

    pub fn has_spare(&self) -> bool {
        !self.spare.is_empty()
    }

    pub fn count(&self) -> usize {
        let lanes = |role: &Role| role.lane.iter().chain(&role.successor).count();
        self.roles.iter().map(lanes).sum::<usize>() + self.spare.len()
    }

    /// Media that can't be played, since the last call.
    pub fn take_troubles(&mut self) -> Vec<(Id, MediaError)> {
        std::mem::take(&mut self.troubles)
    }

    pub fn slots(&self) -> HashMap<Id, Slot> {
        let feed = |open: &Open| Feed {
            source: Arc::clone(&open.source),
            is_proxy: open.is_proxy,
        };
        let slots = self.roles.iter().map(|role| {
            let slot = Slot {
                lane: role.lane.as_ref().map(feed),
                successor: role.successor.as_ref().map(feed),
                is_lost: role.is_lost,
            };
            (role.part.item.clone(), slot)
        });
        slots.collect()
    }

    /// Gives every clip its lane. `scale` is how many pixels of the screen a pixel of the canvas is.
    pub fn tend(&mut self, timeline: &Timeline, moment: &Moment, scale: f64) {
        let mode = Mode::of(moment);
        self.recast(cast(timeline, moment, mode == Mode::Play));
        let has_jumped = self
            .situation
            .as_ref()
            .is_none_or(|before| before.jumps != moment.jumps);
        if has_jumped {
            self.roles.iter_mut().for_each(Role::try_again);
        }
        if mode == Mode::Play && moment.is_moving {
            self.look_for_hunger();
        }
        let tapes: Vec<_> = (0..self.roles.len())
            .map(|index| (self.original(index), self.proxy(index, mode)))
            .collect();
        self.share_out(&tapes, mode, moment, scale);
        for (index, (original, proxy)) in tapes.into_iter().enumerate() {
            self.serve(index, original, proxy);
        }
        self.close_most_spare(mode);
    }

    /// The newest stay, as many as there is room for beside the lanes in use.
    fn close_most_spare(&mut self, mode: Mode) {
        if mode == Mode::Play {
            return self.spare.clear();
        }
        let lanes = |role: &Role| -> u64 {
            let open = role.lane.iter().chain(&role.successor);
            open.map(Open::held).sum()
        };
        let in_use = self.roles.iter().map(lanes).sum();
        let count = spare_that_fit(in_use, self.spare.iter().map(Open::held)).min(MOST_SPARE);
        self.spare.truncate(count);
    }

    fn recast(&mut self, parts: Vec<Part>) {
        let mut before = std::mem::take(&mut self.roles);
        for part in parts {
            let same_clip = |role: &Role| {
                role.part.item == part.item
                    && role.part.media == part.media
                    && role.part.reversed == part.reversed
            };
            let role = match before.iter().position(same_clip) {
                Some(known) => Role {
                    part,
                    ..before.swap_remove(known)
                },
                None => Role::new(part),
            };
            self.roles.push(role);
        }
        for role in before {
            self.spare
                .splice(0..0, role.lane.into_iter().chain(role.successor));
        }
    }

    fn original(&mut self, index: usize) -> Option<Tape> {
        let role = &self.roles[index];
        if role.is_lost {
            return None;
        }
        let media = role.part.media.clone();
        let address = match role.part.reversed {
            Some(part) => self.library.reversed(&media, part),
            None => self.library.original(&media),
        };
        let Some(address) = address else {
            let is_copy_missing = role.part.reversed.is_some();
            self.roles[index].is_lost = true;
            if !is_copy_missing {
                let error = MediaError::NotFound("its file isn't known".into());
                self.troubles.push((media, error));
            }
            return None;
        };
        match self.ask(&address) {
            Asked::Open(file) => Some(Tape { address, file }),
            Asked::Opening => None,
            Asked::Failed(error) => {
                self.roles[index].is_lost = true;
                self.troubles.push((media, error));
                None
            }
        }
    }

    /// At rest it is only opened, so that playback can begin with it.
    fn proxy(&self, index: usize, mode: Mode) -> Option<Tape> {
        let part = &self.roles[index].part;
        if part.reversed.is_some() {
            return None;
        }
        let address = self.library.proxy(&part.media)?;
        if self.bad_proxies.contains(&address) {
            return None;
        }
        match self.ask(&address) {
            Asked::Open(file) if mode != Mode::Rest => Some(Tape { address, file }),
            Asked::Open(_) | Asked::Opening | Asked::Failed(_) => None,
        }
    }

    fn ask(&self, address: &MediaAddress) -> Asked {
        let tell = Arc::clone(&self.tell_opened);
        self.files.ask(address, move || tell())
    }

    fn look_for_hunger(&mut self) {
        for role in &mut self.roles {
            let Some(lane) = role.lane.as_ref().filter(|_| role.part.is_on_screen) else {
                role.hungry_since = None;
                continue;
            };
            let is_still = lane.source.info().frames <= 1;
            if is_still || lane.source.state().ready >= FEW_READY {
                role.hungry_since = None;
            } else {
                role.hungry_since.get_or_insert_with(Instant::now);
            }
        }
        let is_starving = |role: &&mut Role| {
            let hungry = role.hungry_since.map(|since| since.elapsed());
            !role.is_starved && hungry.is_some_and(|time| time >= STARVED_AFTER)
        };
        let starving = self.roles.iter_mut().filter(is_starving);
        if let Some(largest) = starving.max_by_key(|role| role.source_area()) {
            largest.is_starved = true;
        }
    }

    fn share_out(
        &mut self,
        tapes: &[(Option<Tape>, Option<Tape>)],
        mode: Mode,
        moment: &Moment,
        scale: f64,
    ) {
        let clips = self.roles.iter().zip(tapes).map(|(role, (file, proxy))| {
            let state = [
                role.part.is_on_screen,
                file.is_some(),
                proxy.is_some(),
                role.is_starved,
            ];
            (role.part.item.clone(), state)
        });
        let situation = Situation {
            mode,
            jumps: moment.jumps,
            clips: clips.collect(),
        };
        if self.situation.as_ref() == Some(&situation) {
            return;
        }
        let is_fresh = self
            .situation
            .as_ref()
            .is_none_or(|before| before.mode != mode || before.jumps != moment.jumps);
        self.situation = Some(situation);
        let shares = match mode {
            Mode::Play => self.shares_to_play(tapes, is_fresh || !moment.is_moving, scale),
            Mode::Rest => vec![Some(Share::whole(AHEAD_ON_SCREEN, false)); tapes.len()],
            Mode::Drag => tapes
                .iter()
                .map(|(_, proxy)| Some(Share::whole(AHEAD_IN_A_DRAG, proxy.is_some())))
                .collect(),
        };
        for (role, share) in self.roles.iter_mut().zip(shares) {
            role.share = share;
        }
    }

    fn shares_to_play(
        &self,
        tapes: &[(Option<Tape>, Option<Tape>)],
        has_yet_to_begin: bool,
        scale: f64,
    ) -> Vec<Option<Share>> {
        let clips = self.roles.iter().zip(tapes);
        let loads: Vec<_> = clips
            .clone()
            .map(|(role, (file, proxy))| {
                let may_switch = has_yet_to_begin || !role.part.is_on_screen || role.lane.is_none();
                let file = file.as_ref()?;
                load_of(&file.file, role, proxy.is_some(), may_switch, scale)
            })
            .collect();
        let known: Vec<_> = loads.iter().flatten().copied().collect();
        let mut shares = share_out(&known, PLAYBACK_LIMIT).into_iter();
        let shares = loads.iter().map(|load| load.and_then(|_| shares.next()));
        clips
            .zip(shares)
            .map(|((role, (file, proxy)), share)| {
                let is_piped = file.as_ref().is_some_and(|file| is_piped(&file.file));
                let had_proxy = role.lane.as_ref().is_some_and(|lane| lane.is_proxy);
                let keeps_proxy = had_proxy && role.part.is_on_screen && !has_yet_to_begin;
                let needs_proxy = is_piped || role.is_starved || keeps_proxy;
                share.map(|share| Share {
                    plays_proxy: share.plays_proxy || needs_proxy && proxy.is_some(),
                    ..share
                })
            })
            .collect()
    }

    fn serve(&mut self, index: usize, original: Option<Tape>, proxy: Option<Tape>) {
        let Some(share) = self.roles[index].share else {
            return;
        };
        if share.has_to_wait {
            self.roles[index].lane = None;
            return;
        }
        let proxy = proxy.filter(|_| share.plays_proxy);
        let is_proxy = proxy.is_some();
        let Some(tape) = proxy.or(original) else {
            return;
        };
        let role = &mut self.roles[index];
        let is_right = |open: &Open| open.address == tape.address;
        if let Some(lane) = role.lane.as_mut().filter(|lane| is_right(lane)) {
            role.successor = None;
            return lane.adjust(&share);
        }
        if let Some(lane) = role.successor.as_mut().filter(|lane| is_right(lane)) {
            return lane.adjust(&share);
        }
        let first = MediaTime::from_seconds(role.part.seconds);
        match self.open(&tape, is_proxy, first, &share) {
            Ok(lane) => {
                let role = &mut self.roles[index];
                if role.lane.is_some() {
                    role.successor = Some(lane);
                } else {
                    role.lane = Some(lane);
                }
            }
            Err(error) => self.give_up(index, &tape.address, is_proxy, error),
        }
    }

    fn open(
        &mut self,
        tape: &Tape,
        is_proxy: bool,
        first: MediaTime,
        share: &Share,
    ) -> Result<Open, MediaError> {
        let same_file = |open: &Open| open.address == tape.address;
        if let Some(index) = self.spare.iter().position(same_file) {
            let mut lane = self.spare.remove(index);
            lane.adjust(share);
            lane.source.seek(first);
            return Ok(lane);
        }
        let options = LaneOptions {
            first,
            ahead: share.ahead,
            size: share.size,
            wake: Some(Arc::clone(&self.wake)),
        };
        let source = self.decoders.open(&tape.file, options)?;
        Ok(Open {
            address: tape.address.clone(),
            source: Arc::from(source),
            is_proxy,
            size: share.size,
            ahead: share.ahead,
            reference_bytes: tape.file.reference_bytes(),
            layout: layout_of(&tape.file),
        })
    }

    /// The successor of this clip's lane has the frame that is due.
    pub fn promote(&mut self, item: &Id) {
        if let Some(role) = self.role(item)
            && let Some(successor) = role.successor.take()
        {
            role.lane = Some(successor);
        }
    }

    pub fn note_failure(&mut self, item: &Id) {
        let Some(index) = self.roles.iter().position(|role| role.part.item == *item) else {
            return;
        };
        let role = &mut self.roles[index];
        let failure = |open: &Open| open.source.state().error;
        let failed = [&mut role.successor, &mut role.lane]
            .into_iter()
            .find_map(|place| {
                let error = place.as_ref().and_then(failure)?;
                Some((place.take()?, error))
            });
        if let Some((open, error)) = failed {
            self.give_up(index, &open.address, open.is_proxy, error);
        }
    }

    /// A proxy that fails gives way to the original. Without the original the clip isn't shown.
    fn give_up(&mut self, index: usize, address: &MediaAddress, is_proxy: bool, error: MediaError) {
        self.files.forget(address);
        self.situation = None;
        if is_proxy {
            self.bad_proxies.insert(address.clone());
            return;
        }
        let role = &mut self.roles[index];
        role.is_lost = true;
        self.troubles.push((role.part.media.clone(), error));
    }

    fn role(&mut self, item: &Id) -> Option<&mut Role> {
        self.roles.iter_mut().find(|role| role.part.item == *item)
    }
}

impl Role {
    fn new(part: Part) -> Self {
        Self {
            part,
            share: None,
            lane: None,
            successor: None,
            is_lost: false,
            hungry_since: None,
            is_starved: false,
        }
    }

    fn try_again(&mut self) {
        self.is_lost = false;
        self.is_starved = false;
        self.hungry_since = None;
    }

    fn source_area(&self) -> u64 {
        let size = self.lane.as_ref().map(|lane| lane.source.info().size);
        size.map_or(0, |(width, height)| u64::from(width) * u64::from(height))
    }
}

impl Open {
    fn held(&self) -> u64 {
        if self.is_proxy {
            return PROXY_BYTES;
        }
        let size = self.size.unwrap_or(self.source.info().size);
        let frames = self.ahead as u64 * self.layout.frame_bytes(size);
        held_by(self.reference_bytes, frames)
    }

    fn adjust(&mut self, share: &Share) {
        if self.size != share.size {
            self.size = share.size;
            self.source.prefer_size(share.size);
        }
        if self.ahead != share.ahead {
            self.ahead = share.ahead;
            self.source.set_ahead(share.ahead);
        }
    }
}

impl Share {
    fn whole(ahead: usize, plays_proxy: bool) -> Self {
        Self {
            size: None,
            ahead,
            plays_proxy,
            has_to_wait: false,
        }
    }
}

fn load_of(
    file: &MediaFile,
    role: &Role,
    has_proxy: bool,
    may_switch: bool,
    scale: f64,
) -> Option<Load> {
    let info = file.info()?;
    let pixels = |side: f64| (side * scale).ceil().max(2.0) as u32;
    let (width, height) = role.part.drawn;
    let drawn = (pixels(width), pixels(height));
    let is_still = info.frames <= 1;
    Some(Load {
        is_on_screen: role.part.is_on_screen,
        is_still,
        may_switch,
        size: role.lane.as_ref().and_then(|lane| lane.size),
        has_proxy,
        reference_bytes: if is_still { 0 } else { file.reference_bytes() },
        layout: layout_of(file),
        source: info.size,
        drawn: if info.rotation.swaps_sides() {
            (drawn.1, drawn.0)
        } else {
            drawn
        },
    })
}

/// What the frames of a file take. A guess for those that ffmpeg decodes.
fn layout_of(file: &MediaFile) -> PixelLayout {
    match file.index().map(|index| &index.entry) {
        Some(entry) if entry.has_alpha => PixelLayout::Rgba16Float,
        Some(entry) if entry.bit_depth > 8 => PixelLayout::P010,
        Some(_) => PixelLayout::Nv12,
        None if file.info().is_some_and(|info| info.frames <= 1) => PixelLayout::Rgba8,
        None => PixelLayout::I420,
    }
}

fn is_piped(file: &MediaFile) -> bool {
    file.index().is_none() && file.info().is_some_and(|info| info.frames > 1)
}
