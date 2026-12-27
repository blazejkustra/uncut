import type { SourceFault, TestName } from "../lib/broken-copy.ts";

const engine = (test: string): TestName => ["uncut-engine", "export", test];
const mac: TestName = ["uncut-mac", "export", "the_hardware_makes_videos_with_everything_in_its_place"];
const inStep: TestName = ["uncut-mac", "all", "encode::neither_track_has_to_wait_for_the_other_in_4k60"];
const server = (test: string): TestName => ["uncut-server", "all", `exports::${test}`];

export const EXPORT_FAULTS: ReadonlyArray<SourceFault> = [
  {
    name: "the last picture is missing",
    file: "uncut-engine/src/export/write.rs",
    find: "for picture in 0..total {",
    replace: "for picture in 0..total - 1 {",
    caughtBy: engine("every_picture_and_every_click_is_in_its_place"),
  },
  {
    name: "a clip shows the picture before",
    file: "uncut-engine/src/export/pictures.rs",
    find: "MediaTime::from_seconds(wanted.seconds)",
    replace: "MediaTime::from_seconds((wanted.seconds - 0.034).max(0.0))",
    caughtBy: engine("every_picture_and_every_click_is_in_its_place"),
  },
  {
    name: "the sound is 20 ms late",
    file: "uncut-engine/src/export/write.rs",
    find: "            rest: Vec::new(),\n",
    replace: "            rest: vec![[0.0; 2]; 960],\n",
    caughtBy: engine("every_picture_and_every_click_is_in_its_place"),
  },
  {
    name: "the hardware names the wrong colours",
    file: "uncut-mac/src/encode/compressor.rs",
    find: "                kCVImageBufferTransferFunction_ITU_R_709_2,\n",
    replace: "                objc2_core_video::kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ,\n",
    caughtBy: mac,
  },
  {
    name: "the software names the wrong colours",
    file: "uncut-media/src/pipe/encoders.rs",
    find: "transfer_characteristics=1:",
    replace: "transfer_characteristics=6:",
    caughtBy: engine("every_picture_and_every_click_is_in_its_place"),
  },
  {
    name: "a master names no colours",
    file: "uncut-media/src/pipe/encoders.rs",
    find: "setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv",
    replace: "null",
    caughtBy: engine("a_transparent_master_keeps_its_alpha"),
  },
  {
    name: "a file that is there is overwritten",
    file: "uncut-engine/src/export/place.rs",
    find: "    match renameat_with(CWD, file, CWD, output, RenameFlags::NOREPLACE) {",
    replace: "    match renameat_with(CWD, file, CWD, output, RenameFlags::empty()) {",
    caughtBy: engine("nothing_is_overwritten_without_leave"),
  },
  {
    name: "29.97 pictures a second are rounded to 30",
    file: "uncut-media/src/rate.rs",
    find: "let is_ntsc = (fps - whole * 1000.0 / 1001.0).abs() < 0.005;",
    replace: "let is_ntsc = false && whole > 0.0;",
    caughtBy: mac,
  },
  {
    name: "a cancelled export leaves its unfinished video",
    file: "uncut-engine/src/export/place.rs",
    find: "    fn drop(&mut self) {\n        let _ = fs::remove_dir_all(&self.0);\n",
    replace: "    fn drop(&mut self) {\n",
    caughtBy: engine("nothing_is_left_of_a_cancelled_export"),
  },
  {
    name: "a player has to load the whole file before it can begin",
    file: "uncut-mac/src/encode/writer.rs",
    find: "setShouldOptimizeForNetworkUse(true)",
    replace: "setShouldOptimizeForNetworkUse(false)",
    caughtBy: mac,
  },
  {
    name: "an export goes on when it is cancelled",
    file: "uncut-server/src/exports/mod.rs",
    find: "        asked.cancel.cancel();\n",
    replace: "",
    caughtBy: server("a_cancelled_job_leaves_no_file_and_no_process"),
  },
  {
    name: "the encoder waits for one track while the other is due",
    file: "uncut-mac/src/encode/sink.rs",
    find: "self.pictures.len() > MOST_WAITING && is_sound_enough",
    replace: "self.pictures.len() > MOST_WAITING || self.sound.len() > MOST_WAITING && is_sound_enough",
    caughtBy: inStep,
  },
  {
    name: "an export that got stuck stays for ever",
    file: "uncut-server/src/exports/child.rs",
    find: "is_stuck = is_stuck || last_news.elapsed() > limit;",
    replace: "is_stuck = is_stuck || last_news.elapsed() > limit * 1000;",
    caughtBy: ["uncut-server", "lib", "exports::child::tests::an_export_without_progress_is_stopped"],
  },
];
