import type { SourceFault, TestName } from "../lib/broken-copy.ts";

const server =
  (file: string) =>
  (test: string): TestName => ["uncut-server", file, test];
const library = server("library");
const links = server("link_imports");
const recent = server("recent_media");
const own = server("--lib");
const footage = (test: string): TestName => ["uncut-analysis", "--lib", `footage::${test}`];

const freeOnly = library("a_search_offers_only_sounds_with_a_clear_free_licence_and_isnt_sent_twice");
const badFiles = library("a_file_that_isnt_a_good_sound_leaves_nothing");
const cancelled = links("cancel_ends_the_whole_download_and_leaves_no_file");

/** Breaks the sound library, the media of other projects, the footage index and links. */
export const SOUND_FAULTS: ReadonlyArray<SourceFault> = [
  {
    name: "a sound of Openverse with another licence is offered",
    file: "uncut-server/src/sounds/sources.rs",
    find: 'Licence::parse(sound["license"].as_str()?)?;',
    replace: 'Licence::parse(sound["license"].as_str()?).unwrap_or(Licence::By);',
    caughtBy: freeOnly,
  },
  {
    name: "a sound without a licence is offered",
    file: "uncut-server/src/sounds/sources.rs",
    find: 'Licence::parse(sound["license"].as_str()?)?;',
    replace: 'Licence::parse(sound["license"].as_str().unwrap_or("cc0"))?;',
    caughtBy: freeOnly,
  },
  {
    name: "a sound of Freesound that forbids commercial use is offered",
    file: "uncut-server/src/sounds/sources.rs",
    find: "licenses/by/([0-9]",
    replace: "licenses/by[-a-z]*/([0-9]",
    caughtBy: own("sounds::sources::tests::a_sound_without_a_clear_free_licence_is_dropped"),
  },
  {
    name: "Openverse isn't asked for free sounds only",
    file: "uncut-server/src/sounds/sources.rs",
    find: '            ("license", licence),\n',
    replace: "",
    caughtBy: own("sounds::sources::tests::openverse_is_asked_only_for_free_sounds"),
  },
  {
    name: "a sound's address may be one without encryption",
    file: "uncut-server/src/sounds/sources.rs",
    find: '(url.scheme() == "https" || is_of_a_test)',
    replace: '(url.scheme().starts_with("http") || is_of_a_test)',
    caughtBy: own("sounds::sources::tests::a_sound_without_a_safe_address_is_dropped"),
  },
  {
    name: "the key of Freesound goes to Openverse too",
    file: "uncut-server/src/sounds/mod.rs",
    find: "        if source == LibrarySource::Openverse {\n            return Ok(None);",
    replace: "        if source == LibrarySource::Openverse && !self.keys.has(KeyProvider::Freesound).await {\n            return Ok(None);",
    caughtBy: library("freesound_gets_the_key_in_its_header_and_nobody_else_does"),
  },
  {
    name: "a page is saved as a sound",
    file: "uncut-server/src/sounds/download.rs",
    find: "if !may_be_sound(&kind) {",
    replace: "if false && !may_be_sound(&kind) {",
    caughtBy: badFiles,
  },
  {
    name: "a file without an end is written until the disk is full",
    file: "uncut-server/src/sounds/download.rs",
    find: "if length > LARGEST_SOUND {",
    replace: "if false && length > LARGEST_SOUND {",
    caughtBy: library("a_file_without_an_end_is_cut_off"),
  },
  {
    name: "a sound is saved through a media folder that leads out of the project",
    file: "uncut-store/src/in_project.rs",
    find: "if place != real_project && place.starts_with(&real_project) =>",
    replace: "if place != real_project =>",
    caughtBy: library("a_media_folder_that_leads_out_of_the_project_gets_nothing"),
  },
  {
    name: "Uncut goes on asking after the source said stop",
    file: "uncut-server/src/sounds/limits.rs",
    find: "        if self.stopped.is_some() {\n",
    replace: "        if false && self.stopped.is_some() {\n",
    caughtBy: library("a_source_that_says_stop_isnt_asked_again"),
  },
  {
    name: "a download leaves one of its parts",
    file: "uncut-server/src/link_imports/files.rs",
    find: "for file in self.files() {",
    replace: "for file in self.files().into_iter().skip(1) {",
    caughtBy: own("link_imports::files::tests::a_file_never_takes_the_place_of_another"),
  },
  {
    name: "a download leaves its parts when its plugin dies",
    file: "uncut-server/src/link_imports/mod.rs",
    find: "                on_disk(move || landing.clear()).await?;\n",
    replace: "                drop(landing);\n",
    caughtBy: links("a_plugin_that_dies_leaves_no_file"),
  },
  {
    name: "a cancelled download goes on",
    file: "uncut-server/src/link_imports/mod.rs",
    find: "        if let Some(running) = self.running().get(job) {\n            running.cancel.cancel();",
    replace: "        if let Some(running) = self.running().get(job) {\n            let _ = running;",
    caughtBy: cancelled,
  },
  {
    name: "a download that is no media stays",
    file: "uncut-server/src/link_imports/mod.rs",
    find: "            remove(file).await;\n            let problem = taken",
    replace: "            let problem = taken",
    caughtBy: links("a_download_that_is_no_media_is_removed"),
  },
  {
    name: "a download lands outside the project",
    file: "uncut-store/src/in_project.rs",
    find: "if place != real_project && place.starts_with(&real_project) =>",
    replace: "if place != real_project =>",
    caughtBy: links("a_download_never_lands_outside_the_project"),
  },
  {
    name: "a download takes the place of another file",
    file: "uncut-server/src/link_imports/files.rs",
    find: "Ok(false) => number += 1,",
    replace: "Ok(false) => return target,",
    caughtBy: own("link_imports::files::tests::a_file_never_takes_the_place_of_another"),
  },
  {
    name: "a link with a password is taken",
    file: "uncut-server/src/link_imports/names.rs",
    find: "url.password().is_some_and(|word| !word.is_empty())",
    replace: "false",
    caughtBy: own("link_imports::names::tests::only_links_to_sites_without_a_password_are_taken"),
  },
  {
    name: "a file of another project is used where it is",
    file: "uncut-server/src/recent_media/reuse.rs",
    find: "has_project.then(|| folder.to_path_buf())",
    replace: "(!has_project).then(|| folder.to_path_buf())",
    caughtBy: recent("a_file_of_another_project_is_copied_and_any_other_stays_where_it_is"),
  },
  {
    name: "a search stays in no project",
    file: "uncut-analysis/src/footage/store.rs",
    find: "WHERE dir = ?3)",
    replace: "WHERE dir != ?3)",
    caughtBy: footage("store::tests::a_search_can_stay_in_a_project_and_a_copied_clip_is_one_clip_in_two_places"),
  },
  {
    name: "a project on a disk that is away is forgotten",
    file: "uncut-analysis/src/footage/indexer/scan.rs",
    find: "!folder.exists() && folder.parent().is_some_and(Path::exists)",
    replace: "!folder.exists()",
    caughtBy: footage("indexer::tests::a_project_on_a_disk_that_is_away_keeps_its_clips_and_removed_media_goes"),
  },
  {
    name: "a clip that fails is tried for ever",
    file: "uncut-analysis/src/footage/indexer/run.rs",
    find: "!state.failed.contains(&clip.fingerprint)\n                && !warned",
    replace: "!warned",
    caughtBy: footage("indexer::tests::a_clip_that_fails_is_reported_and_isnt_tried_again"),
  },
];
