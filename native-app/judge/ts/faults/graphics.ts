import type { SourceFault, TestName } from "../lib/broken-copy.ts";

const PERFORMER = "uncut-engine/src/graphics/performer.rs";
const INSERTS = "uncut-engine/src/graphics/inserts.rs";
const PLAN = "uncut-engine/src/plan.rs";
const REHEARSAL = "uncut-engine/src/player/rehearsal.rs";
const DRAWINGS = "uncut-engine/src/player/drawings.rs";

const still = (test: string): TestName => ["uncut-engine", "graphics", test];
const played = (test: string): TestName => ["uncut-engine", "all", `player_graphics::${test}`];

export const GRAPHICS_FAULTS: ReadonlyArray<SourceFault> = [
  {
    name: "a graphic runs a frame late",
    file: PERFORMER,
    find: "script.draw(frame / fps)",
    replace: "script.draw((frame - 1.0).max(0.0) / fps)",
    caughtBy: still("a_graphic_runs_on_its_own_time"),
  },
  {
    name: "a graphic forgets the changes of its elements",
    file: PERFORMER,
    find: "        let script = script.map(|mut script| {\n            script.change_elements(edits_of(item));\n",
    replace: "        let script = script.map(|script| {\n",
    caughtBy: still("an_items_changes_to_the_elements_are_drawn"),
  },
  {
    name: "a graphic that fails is left out of the video without a word",
    file: "uncut-engine/src/export/pictures.rs",
    find: "Performance::Failed(sentence_of(project, &cue, &trouble), Vec::new())",
    replace: "{ let _ = sentence_of(project, &cue, &trouble); Performance::Nothing }",
    caughtBy: still("a_graphic_that_fails_stops_the_export_and_says_where"),
  },
  {
    name: "a missing file is left out without a warning",
    file: "uncut-engine/src/export/pictures.rs",
    find: "        self.warn_of_missing(&drawn);\n",
    replace: "        if false {\n            self.warn_of_missing(&drawn);\n        }\n",
    caughtBy: still("a_graphic_without_its_file_is_left_out_with_a_warning"),
  },
  {
    name: "videos in a graphic stand still",
    file: INSERTS,
    find: "let at = MediaTime::from_seconds(*seconds);",
    replace: "let at = MediaTime::from_seconds(seconds.floor());",
    caughtBy: still("media_in_a_graphic_show_the_frame_that_was_asked_for"),
  },
  {
    name: "a shader that can't be compiled reaches the GPU",
    file: PERFORMER,
    find: "check_node_shader(&shader.wgsl).err()",
    replace: "check_node_shader(&shader.wgsl).err().filter(|_| false)",
    caughtBy: still("a_shader_that_cant_be_compiled_is_the_graphics_trouble"),
  },
  {
    name: "motion blur is left out",
    file: PERFORMER,
    find: "Some(blur) => blur.shutter.open(frame, blur.most, &mut draw),",
    replace: "Some(_) => Ok(vec![draw(frame)?]),",
    caughtBy: still("motion_blur_smears_what_moves_and_keeps_what_doesnt"),
  },
  {
    name: "the pictures of components aren't asked for",
    file: PLAN,
    find: "planned.inserts.extend(Insert::of(&layer.item, lists));",
    replace: "if lists.len() > 1 { planned.inserts.extend(Insert::of(&layer.item, lists)); }",
    caughtBy: still("a_component_brings_its_picture"),
  },
  {
    name: "a component is cut at the round corners of its box",
    file: PLAN,
    find: "radius: if is_component { 0.0 } else { clip_box.radius },",
    replace: "radius: if is_component && clip_box.radius < 0.0 { 0.0 } else { clip_box.radius },",
    caughtBy: still("a_component_is_never_cut_at_its_box"),
  },
  {
    name: "an old graphic leaves nothing in its place",
    file: PLAN,
    find: "if lists.is_empty() && has_failed {",
    replace: "if false && has_failed {",
    caughtBy: still("a_single_picture_goes_on_without_a_graphic_that_cant_be_read"),
  },
  {
    name: "threads of an export mix their pictures up",
    file: "uncut-engine/src/export/scripts.rs",
    find: "let frame = self.times.frame_of(picture);",
    replace: "let frame = self.times.frame_of(picture ^ 1);",
    caughtBy: still("a_graphic_runs_on_its_own_time"),
  },
  {
    name: "a graphic is only drawn when its frame is due",
    file: REHEARSAL,
    find: "    cues.extend(entrances(look, direction * speed));\n    cues\n",
    replace: "    cues.truncate(0 * entrances(look, direction * speed).len());\n    cues\n",
    caughtBy: played("a_graphic_shows_from_its_first_frame_on"),
  },
  {
    name: "a graphic that fails vanishes from the viewer",
    file: DRAWINGS,
    find: "Performance::Failed(failure.message.clone(), stand_in())",
    replace: "Performance::Failed(failure.message.clone(), Lists::new())",
    caughtBy: played("a_graphic_that_fails_keeps_its_last_picture_and_playback_goes_on"),
  },
  {
    name: "a script that hangs is asked again for every frame",
    file: PERFORMER,
    find: "open.rest = trouble.map(|trouble| (Instant::now() + REST, trouble.clone()));",
    replace: "open.rest = trouble.map(|trouble| (Instant::now(), trouble.clone()));",
    caughtBy: played("a_graphic_that_hangs_doesnt_hold_up_the_others_nor_playback"),
  },
  {
    name: "a script that changed on disk is still drawn as it was",
    file: PERFORMER,
    find: "self.open.get_mut(&item.id).is_some_and(Open::has_changed)",
    replace: "self.open.get_mut(&item.id).is_some_and(|open| open.has_changed() && false)",
    caughtBy: played("a_script_that_changes_on_disk_is_drawn_again"),
  },
  {
    name: "an edit takes every graphic off the screen",
    file: DRAWINGS,
    find: "self.last.retain(|item, _| graphics.contains(&item));",
    replace: "self.last.retain(|item, _| graphics.contains(&item) && false);",
    caughtBy: played("an_edit_that_breaks_a_graphic_keeps_its_last_picture"),
  },
  {
    name: "a warm compositor has never masked anything",
    file: "uncut-render/src/warm_drawings.rs",
    find: "        mask: Some(vec![filled(area, Fill::Solid(WHITE))]),\n",
    replace: "",
    caughtBy: ["uncut-render", "lib", "a_warm_compositor_has_every_program_of_a_graphic"],
  },
];
