import type { SourceFault, TestName } from "../lib/broken-copy.ts";

type Change = readonly [name: string, find: string, replace: string, caughtBy: TestName];

const faults = (file: string, changes: ReadonlyArray<Change>): Array<SourceFault> =>
  changes.map(([name, find, replace, caughtBy]) => ({ name, file, find, replace, caughtBy }));

const inMedia = (test: string): TestName => ["uncut-media", "copies", test];
const inServer = (test: string): TestName => ["uncut-server", "copies", test];
const inWorker = (test: string): TestName => ["uncut-server", "drawn_copies", test];
const inPlayer = (test: string): TestName => ["uncut-mac", "copies", test];

/** Small and backwards copies, from the files to what the player does with them. */
export const COPY_FAULTS: ReadonlyArray<SourceFault> = [
  ...faults("uncut-media/src/copies/small.rs", [
    [
      "a copy is kept although its footage changed meanwhile",
      "        .and_then(|()| check_unchanged(copy, weight))\n",
      "",
      inMedia("a_copy_that_is_cancelled_or_out_of_date_leaves_nothing"),
    ],
    [
      "a copy that was stopped stays under its temporary name",
      "        let _ = fs::remove_file(&temporary);\n",
      "",
      inMedia("a_copy_that_is_cancelled_or_out_of_date_leaves_nothing"),
    ],
    ["HEVC doesn't count as heavy", '        || load.codec == "hevc"\n', "", inMedia("only_heavy_footage_needs_a_small_copy")],
    [
      "small videos are enlarged",
      "scale=w='min({SIZE},iw)':h='min({SIZE},ih)'",
      "scale=w={SIZE}:h={SIZE}",
      inMedia("a_small_copy_fits_the_box_and_stands_upright"),
    ],
    [
      "a copy of an HD video without tags doesn't say its colours",
      "        if self.is_untagged_hd {",
      "        if false {",
      inMedia("a_small_copy_fits_the_box_and_stands_upright"),
    ],
    [
      "a copy has its name before it is whole",
      "    let temporary = cached.temporary()?;",
      "    cached.temporary()?;\n    let temporary = cached.path();",
      inServer("a_server_that_is_killed_while_it_makes_a_copy_leaves_nothing_that_is_used"),
    ],
  ]),
  ...faults("uncut-media/src/copies/small.rs", [
    [
      "the sound of a drawn copy moves with its first picture",
      '"-v", "error", "-copyts"',
      '"-v", "error"',
      inWorker("the_sound_stays_where_it_is"),
    ],
    [
      "ffmpeg takes the colours of neighbours when it tones HDR down",
      'format!("{toned}:flags={FULL_COLOUR}")',
      "toned",
      inPlayer("a_small_copy_keeps_enough_of_the_pictures"),
    ],
    [
      "nobody steps in when the GPU can't draw a copy",
      "        if matches!(drawn, Ok(()) | Err(MediaError::Cancelled)) {\n            return drawn;\n        }\n    }\n    let mut tell",
      "        return drawn;\n    }\n    let mut tell",
      inWorker("ffmpeg_makes_the_copy_when_the_gpu_cant"),
    ],
  ]),
  ...faults("uncut-mac/src/encode/small_copy.rs", [
    [
      "pictures are made smaller before they are toned down",
      "    reader.start_at(MediaTime::ZERO)?;\n",
      "    reader.set_size(Some((1280, 720)));\n    reader.start_at(MediaTime::ZERO)?;\n",
      inPlayer("the_pictures_of_a_small_copy_are_those_of_an_export"),
    ],
    [
      "a drawn picture shows too early",
      "(time(oldest.from), time(oldest.to))",
      "(time(oldest.from.minus(MediaTime::new(1, 500))), time(oldest.to))",
      inWorker("every_picture_shows_when_that_of_the_footage_does"),
    ],
    [
      "a turned video is drawn lying",
      "Rotation::Clockwise90 | Rotation::Clockwise270 => (height, width)",
      "Rotation::Clockwise90 | Rotation::Clockwise270 => (width, height)",
      inWorker("a_copy_stands_upright_in_colours_everybody_knows"),
    ],
    [
      "a copy keeps less of the pictures",
      "share: 0.83",
      "share: 0.5",
      inPlayer("a_small_copy_keeps_enough_of_the_pictures"),
    ],
    [
      "nothing holds the size of a copy down",
      "most_bits: Some(SMALL_COPY_BITS)",
      "most_bits: None",
      inPlayer("a_small_copy_of_noise_stays_small"),
    ],
  ]),
  ...faults("uncut-media/src/copies/backwards.rs", [
    [
      "the pieces of a backwards copy come first one first",
      "        pieces.reverse();\n",
      "",
      inMedia("a_backwards_copy_shows_the_pictures_of_its_range_last_first"),
    ],
    [
      "a piece begins half a picture late",
      "(self.seconds(piece.from) - picture / 2.0).max(0.0)",
      "self.seconds(piece.from) + picture / 2.0",
      inMedia("a_backwards_copy_shows_the_pictures_of_its_range_last_first"),
    ],
    [
      "the sound of a backwards copy runs forwards",
      "atrim=duration={length},areverse",
      "atrim=duration={length}",
      inMedia("the_sound_of_a_backwards_copy_is_backwards_and_joined_without_a_gap"),
    ],
  ]),
  ...faults("uncut-server/src/copies/mod.rs", [
    [
      "copies are made while it plays",
      "self.is_exporting || self.is_playing",
      "self.is_exporting",
      inServer("copies_wait_for_exports_and_playback_and_exports_make_what_they_need"),
    ],
    [
      "copies are made during exports",
      "self.is_exporting || self.is_playing",
      "self.is_playing",
      ["uncut-server", "lib", "exports_playback_and_backwards_copies_go_first"],
    ],
  ]),
  ...faults("uncut-server/src/copies/small.rs", [
    [
      "a copy of footage that has changed is still played",
      "self.copy().find().filter(|_| is_current)",
      "self.copy().find().filter(|_| is_current || true)",
      inServer("heavy_footage_gets_a_small_copy_that_goes_when_the_footage_changes"),
    ],
    [
      "what a killed run left behind stays",
      "CopyFileState::Abandoned => super::remove(&file)",
      "CopyFileState::Abandoned => {}",
      inServer("what_a_run_left_behind_goes_and_what_is_whole_is_used"),
    ],
  ]),
  ...faults("uncut-server/src/copies/table.rs", [
    ["a copy goes on after its project was closed", "        before.iter().for_each(Entry::stop);\n", "", inServer("closing_the_project_stops_its_copies")],
  ]),
  ...faults("uncut-server/src/library.rs", [
    [
      "exports don't find backwards copies",
      "copy.map(MediaAddress::File)\n    }\n\n    fn matte",
      "copy.map(MediaAddress::File).filter(|_| false)\n    }\n\n    fn matte",
      inServer("copies_wait_for_exports_and_playback_and_exports_make_what_they_need"),
    ],
  ]),
  ...faults("uncut-engine/src/player/control.rs", [
    [
      "a copy that comes late isn't looked for",
      "Order::FootageChanged => self.look_for_copies(),",
      "Order::FootageChanged => {}",
      inPlayer("a_backwards_copy_that_comes_late_is_seen_and_heard"),
    ],
    [
      "the sound of a copy that comes late stays away",
      "            self.install(Arc::clone(timeline));\n        }\n    }\n\n    /// Returns how long",
      "            let _ = timeline;\n        }\n    }\n\n    /// Returns how long",
      inPlayer("a_backwards_copy_that_comes_late_is_seen_and_heard"),
    ],
  ]),
  ...faults("uncut-engine/src/player/lanes.rs", [
    [
      "a lane that can't keep up stays on the original",
      "            largest.is_starved = true;\n",
      "            let _ = largest;\n",
      inPlayer("a_lane_that_cant_keep_up_goes_on_with_its_copy_in_the_middle_of_a_shot"),
    ],
  ]),
];
