export interface PlayerFault {
  readonly name: string;
  /** In native-app/crates. */
  readonly file: string;
  readonly find: string;
  readonly replace: string;
  /** The crate and the test that fails. */
  readonly caughtBy: readonly [crate: "uncut-engine" | "uncut-mac", test: string];
}

export const PLAYER_FAULTS: ReadonlyArray<PlayerFault> = [
  {
    name: "every picture is one frame late",
    file: "uncut-engine/src/player/target.rs",
    find: "    let at = MediaTime::from_seconds(picture.seconds);\n    if let Some(successor)",
    replace: "    let at = MediaTime::from_seconds((picture.seconds - 1.0 / 30.0).max(0.0));\n    if let Some(successor)",
    caughtBy: ["uncut-mac", "a_seek_shows_the_very_frame_the_typescript_core_names"],
  },
  {
    name: "the clock leaves out the output's delay",
    file: "uncut-audio/src/clock/mod.rs",
    find: "        at.0 + self.delay.load(Ordering::Acquire)\n",
    replace: "        at.0\n",
    caughtBy: ["uncut-engine", "pictures_and_sound_leave_together"],
  },
  {
    name: "the clock goes on counting the sound before a seek",
    file: "uncut-audio/src/clock/mod.rs",
    find: "stretch.epoch >= self.cuts.now().silenced",
    replace: "stretch.epoch > 0 || self.cuts.now().silenced == 0",
    caughtBy: ["uncut-engine", "after_a_seek_nothing_of_the_old_place_shows_or_counts"],
  },
  {
    name: "a clip that has gone keeps its decoder",
    file: "uncut-engine/src/player/lanes.rs",
    find: "        for role in before {\n",
    replace: "        for role in before {\n            std::mem::forget(role.lane.as_ref().map(|open| Arc::clone(&open.source)));\n",
    caughtBy: ["uncut-mac", "no_decoder_is_left_behind"],
  },
  {
    name: "after a pause the lanes stay open",
    file: "uncut-engine/src/player/control.rs",
    find: "        if self.lanes.has_spare() {\n",
    replace: "        if false {\n",
    caughtBy: ["uncut-mac", "ten_seconds_after_a_pause_the_decoders_are_gone_and_come_back"],
  },
  {
    name: "a drag waits for every place on its way",
    file: "uncut-engine/src/player/target.rs",
    find: "self.since.elapsed() < CHASE_LIMIT",
    replace: "self.since.elapsed() < CHASE_LIMIT * 100",
    caughtBy: ["uncut-engine", "a_drag_leaves_a_picture_that_never_comes"],
  },
  {
    name: "an edit begins again at the old place",
    file: "uncut-engine/src/player/transport.rs",
    find: "            if kind == Kind::Timeline && state.kind == kind {\n",
    replace: "            if false {\n",
    caughtBy: ["uncut-engine", "an_edit_while_it_plays_goes_on_from_the_same_place"],
  },
  {
    name: "a picture is drawn again although nothing changed",
    file: "uncut-engine/src/player/render.rs",
    find: "        if is_same && !self.is_dirty {\n",
    replace: "        if false && is_same && !self.is_dirty {\n",
    caughtBy: ["uncut-engine", "nothing_is_drawn_while_nothing_changes"],
  },
  {
    name: "a proxy is only opened when playback has begun",
    file: "uncut-engine/src/player/lanes.rs",
    find: "        if part.reversed.is_some() {\n            return None;\n        }\n        let address = self.library.proxy",
    replace: "        if mode == Mode::Rest || part.reversed.is_some() {\n            return None;\n        }\n        let address = self.library.proxy",
    caughtBy: ["uncut-mac", "large_layers_play_their_proxies_from_the_start_and_rest_on_their_originals"],
  },
  {
    name: "after a drag the proxy's picture stays",
    file: "uncut-engine/src/player/target.rs",
    find: "if stays && feed.is_proxy && has_original =>",
    replace: "if false && stays && feed.is_proxy && has_original =>",
    caughtBy: ["uncut-engine", "a_drag_shows_the_proxy_and_its_end_the_original"],
  },
];
