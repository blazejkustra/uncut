import type { SourceFault, TestName } from "../lib/broken-copy.ts";

type Change = readonly [name: string, find: string, replace: string, caughtBy: TestName];

const faults = (file: string, changes: ReadonlyArray<Change>): Array<SourceFault> =>
  changes.map(([name, find, replace, caughtBy]) => ({ name, file, find, replace, caughtBy }));

const inMedia = (test: string): TestName => ["uncut-media", "all", `copies::${test}`];
const inWorker = (test: string): TestName => ["uncut-server", "all", `drawn_copies::${test}`];
const inPlayer = (test: string): TestName => ["uncut-mac", "copies", test];

/** Small copies. A run builds the whole server, so there are only ten. */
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
      inMedia("a_file_under_its_temporary_name_is_no_copy_until_it_is_whole"),
    ],
  ]),
  ...faults("uncut-media/src/copies/small.rs", [
    [
      "the first picture of a drawn copy shows at once although that of the footage waits",
      '"-v", "error", "-copyts"',
      '"-v", "error"',
      inWorker("every_picture_shows_when_that_of_the_footage_does"),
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
  ]),
];
